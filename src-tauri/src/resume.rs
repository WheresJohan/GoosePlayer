use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;

pub const MIN_POSITION: f64 = 3.0;
pub const NEAR_END_SECONDS: f64 = 15.0;
pub const NEAR_END_RATIO: f64 = 0.95;
pub const MAX_ENTRIES: usize = 500;
/// Selective clears need cross-process coordination only for live sessions.
/// Their markers are opaque one-way tokens and bounded so the active file
/// cannot grow a readable or unbounded history of deleted sources.
pub const MAX_CLEARED: usize = 500;
const TOKEN_PREFIX: &str = "h:";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResumeEntry {
    pub position: f64,
    pub duration: f64,
    pub updated: u64,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ResumeFile {
    #[serde(default)]
    pub entries: HashMap<String, ResumeEntry>,
    /// Profile-wide generation raised by Clear all. It stores only a number,
    /// never the names of the deleted sources; every older session is blocked.
    #[serde(default)]
    pub epoch: u64,
    /// Monotonic generation of every clear operation. Selective markers and
    /// session starts use this sequence, so a bounded marker table can retain
    /// the retirement watermark without raising its size.
    #[serde(default)]
    pub sequence: u64,
    /// Highest selective marker generation discarded by the storage bound.
    /// A session that started before this watermark and has no surviving marker
    /// must prove it still owns a persisted entry; otherwise it is uncertain
    /// and cannot write.
    #[serde(default)]
    pub retired: u64,
    /// Per-source selective-clear generations, keyed by an opaque hash token
    /// (`h:<sha256>`) rather than the source path or URL. A progress write is
    /// accepted only by a playback session that started at or after the marker.
    #[serde(default)]
    pub cleared: HashMap<String, u64>,
    /// Generation each persisted entry was written at, so stale inline copies
    /// can be told apart from genuinely fresh progress after a clear.
    #[serde(default)]
    pub generations: HashMap<String, u64>,
    /// Opaque tokens of sources with a live playback session. Markers for
    /// these sources are pinned inside the bounded marker table; when a source
    /// is not marked too, the live-session token proves an unrelated session
    /// was not cleared. Only hash tokens and timestamps are stored.
    #[serde(default)]
    pub active: HashMap<String, u64>,
    /// Legacy/scalar view of the first owner for an active token (kept for
    /// compatibility with earlier files and diagnostics).
    #[serde(default)]
    pub active_owner: HashMap<String, u64>,
    /// All concurrent live session owners for each active token. Two windows
    /// on one file each keep their own claim until that window releases it.
    #[serde(default)]
    pub active_owners: HashMap<String, Vec<u64>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SessionStamp {
    /// Durable generations observed from disk. They are advanced only when
    /// this store successfully commits a clear it authored, never merely
    /// projected for an uncommitted failure.
    started_sequence: u64,
    profile_epoch: u64,
    session_id: u64,
    client_session: u64,
    /// Pending local clears that existed when this session started. They are
    /// local recovery permission only and become durable after a successful
    /// commit of the corresponding pending operation.
    local_clear: bool,
    local_clear_all: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct ClearAttempt {
    baseline_sequence: u64,
    baseline_epoch: u64,
    marker: Option<u64>,
    entry: Option<ResumeEntry>,
}

#[derive(Clone, Debug, PartialEq)]
struct ClearAllAttempt {
    baseline_sequence: u64,
    baseline_epoch: u64,
    entries: HashMap<String, ResumeEntry>,
    cleared: HashMap<String, u64>,
    generations: HashMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq)]
enum ClearAllEffect {
    None,
    Whole(u64),
    Reconcile { next: u64, removed: Vec<String> },
    Discarded,
}

pub struct ResumeStore {
    path: PathBuf,
    file: ResumeFile,
    dirty: bool,
    /// Local changes since the last successful save. A save reads the latest
    /// disk file inside the cross-process lock and applies only these intended
    /// changes, so a stale in-memory copy cannot resurrect another window's
    /// cleared entry. Every pending operation carries the sessions stamp that
    /// produced it, even if the same process later starts another session.
    pending_set: HashMap<String, (ResumeEntry, SessionStamp)>,
    pending_clear: HashMap<String, ClearAttempt>,
    pending_delete: HashMap<String, SessionStamp>,
    clear_all_pending: bool,
    clear_all_attempt: Option<ClearAllAttempt>,
    /// True once a save attempt for a pending Clear all failed. Retries then
    /// validate the original snapshot so they cannot erase newer progress.
    clear_all_failed: bool,
    /// Per-source playback session stamps (set by a fresh load). Loading B
    /// changes B's stamp (and the default for sources not yet opened) but never
    /// advances an old A session into the post-clear generation.
    sessions: HashMap<String, SessionStamp>,
    /// Default stamp for a source that has not been explicitly opened in this
    /// process. A fresh load advances it; Clear all blocks older values.
    session_profile: u64,
    session_started_sequence: u64,
    /// Sources cleared in this session; a periodic engine save or a delayed
    /// page record from the old local session is blocked until a fresh load.
    suppressed: std::collections::HashSet<String>,
    /// The single live active claim owned by this process/window.
    active_claim: Option<(String, String, u64)>,
    /// Sources whose local playback session ended (turnover or Home); late
    /// callbacks are rejected until a fresh load starts a new session.
    ended_sessions: std::collections::HashSet<String>,
}

static NEXT_SESSION_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn new_session_id() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = NEXT_SESSION_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id() as u64;
    let mixed = nanos.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (pid << 32) ^ seq;
    (mixed & 0x000F_FFFF_FFFF_FFFF).max(1)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// One identity for sessions and history: Windows file paths are
/// case-insensitive and may use either slash; URL paths and query strings are
/// case-sensitive and stay exactly as written.
pub fn key_for(path: &str) -> String {
    crate::history::source_key(path)
}

fn token_for(normalized_key: &str) -> String {
    let digest = Sha256::digest(normalized_key.as_bytes());
    let mut token = String::with_capacity(TOKEN_PREFIX.len() + digest.len() * 2);
    token.push_str(TOKEN_PREFIX);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(token, "{byte:02x}");
    }
    token
}

fn is_token(value: &str) -> bool {
    value.len() == TOKEN_PREFIX.len() + 64
        && value.starts_with(TOKEN_PREFIX)
        && value[TOKEN_PREFIX.len()..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn sync_active_owner(active_owner: &mut HashMap<String, u64>, token: &str, owners: &[u64]) {
    if let Some(first) = owners.first() {
        active_owner.insert(token.to_string(), *first);
    } else {
        active_owner.remove(token);
    }
}

fn prune_active(
    active: &mut HashMap<String, u64>,
    owner: &mut HashMap<String, u64>,
    owners: &mut HashMap<String, Vec<u64>>,
) {
    if active.len() > MAX_CLEARED {
        let mut ordered: Vec<(String, u64)> = active
            .iter()
            .map(|(key, touched)| (key.clone(), *touched))
            .collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let keep: std::collections::HashSet<String> = ordered
            .into_iter()
            .take(MAX_CLEARED)
            .map(|(key, _)| key)
            .collect();
        active.retain(|key, _| keep.contains(key));
    }
    owners.retain(|key, list| {
        if !active.contains_key(key) || list.is_empty() {
            return false;
        }
        list.truncate(MAX_CLEARED);
        true
    });
    let snapshot: Vec<(String, Vec<u64>)> = owners
        .iter()
        .map(|(key, list)| (key.clone(), list.clone()))
        .collect();
    owner.clear();
    for (key, list) in snapshot {
        sync_active_owner(owner, &key, &list);
    }
}

fn prune_cleared(
    markers: &mut HashMap<String, u64>,
    retired: &mut u64,
    active: &HashMap<String, u64>,
) -> bool {
    if markers.len() <= MAX_CLEARED {
        return false;
    }
    let mut pinned: std::collections::HashSet<String> = markers
        .keys()
        .filter(|key| active.contains_key(*key))
        .cloned()
        .collect();
    if pinned.len() > MAX_CLEARED {
        let mut list: Vec<String> = pinned.into_iter().collect();
        list.sort();
        list.truncate(MAX_CLEARED);
        pinned = list.into_iter().collect();
    }
    let budget = MAX_CLEARED.saturating_sub(pinned.len());
    let mut ordered: Vec<(String, u64)> = markers
        .iter()
        .filter(|(key, _)| !pinned.contains(*key))
        .map(|(key, generation)| (key.clone(), *generation))
        .collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let keep: std::collections::HashSet<String> = pinned
        .into_iter()
        .chain(ordered.into_iter().take(budget).map(|(key, _)| key))
        .collect();
    let evicted = markers
        .iter()
        .filter(|(key, _)| !keep.contains(*key))
        .map(|(_, generation)| *generation)
        .max()
        .unwrap_or(0);
    *retired = (*retired).max(evicted);
    markers.retain(|key, _| keep.contains(key));
    true
}

/// Convert legacy readable `cleared` entries into opaque tokens, bound the
/// map, and fill the monotonic sequence for files written before it existed.
fn migrate_markers(file: &mut ResumeFile) -> bool {
    let mut changed = false;
    let mut converted: HashMap<String, u64> = HashMap::new();
    for (key, generation) in file.cleared.drain() {
        let token = if is_token(&key) {
            key
        } else {
            changed = true;
            token_for(&key_for(&key))
        };
        let entry = converted.entry(token).or_insert(0);
        *entry = (*entry).max(generation);
    }
    file.cleared = converted;
    // Migrate the old scalar owner into the concurrent owner list, and retire
    // active timestamps from old builds that had no owner at all.
    let old_active = file.active.clone();
    let old_owner = file.active_owner.clone();
    let old_owners = file.active_owners.clone();
    for (token, owner) in &file.active_owner {
        let list = file.active_owners.entry(token.clone()).or_default();
        if !list.contains(owner) {
            list.push(*owner);
        }
    }
    let owned: std::collections::HashSet<String> = file
        .active_owners
        .keys()
        .filter(|key| file.active.contains_key(*key) && !file.active_owners[*key].is_empty())
        .cloned()
        .collect();
    file.active.retain(|key, _| owned.contains(key));
    file.active_owners.retain(|key, list| {
        owned.contains(key) && {
            list.retain(|owner| *owner != 0);
            !list.is_empty()
        }
    });
    prune_active(&mut file.active, &mut file.active_owner, &mut file.active_owners);
    if file.active != old_active
        || file.active_owner != old_owner
        || file.active_owners != old_owners
    {
        changed = true;
    }
    let active_snapshot = file.active.clone();
    changed |= prune_cleared(&mut file.cleared, &mut file.retired, &active_snapshot);
    let max_needed = file
        .epoch
        .max(file.retired)
        .max(file.cleared.values().copied().max().unwrap_or(0))
        .max(file.generations.values().copied().max().unwrap_or(0));
    if file.sequence < max_needed {
        file.sequence = max_needed;
        changed = true;
    }
    changed
}

fn parse_file(path: &std::path::Path) -> Option<ResumeFile> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<ResumeFile>(&text).ok()
}

fn read_file_migrated(path: &std::path::Path) -> Option<ResumeFile> {
    let mut file = parse_file(path)?;
    migrate_markers(&mut file);
    Some(file)
}

/// Rewrite a legacy active file under the cross-process lock without dropping
/// another window's concurrent changes.
fn migrate_file_on_disk(path: &std::path::Path) -> Result<ResumeFile, String> {
    crate::file_lock::with_file_lock(path, || {
        let mut state = parse_file(path).unwrap_or_default();
        if migrate_markers(&mut state) {
            let json = serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
            crate::paths::write_atomic(path, &json).map_err(|error| error.to_string())?;
        }
        Ok(state)
    })
}

fn is_finished(position: f64, duration: f64) -> bool {
    duration <= 0.0
        || position >= duration - NEAR_END_SECONDS
        || position / duration >= NEAR_END_RATIO
}

pub fn resume_point(entry: &ResumeEntry) -> Option<f64> {
    if entry.duration <= 0.0 {
        return None;
    }
    if entry.position < MIN_POSITION || is_finished(entry.position, entry.duration) {
        None
    } else {
        Some(entry.position)
    }
}

impl ResumeStore {
    pub fn load(path: PathBuf) -> Self {
        let mut file = parse_file(&path).unwrap_or_default();
        let migrated = migrate_markers(&mut file);
        let mut store = Self {
            path: path.clone(),
            session_profile: file.epoch,
            session_started_sequence: 0,
            file,
            dirty: false,
            pending_set: HashMap::new(),
            pending_clear: HashMap::new(),
            pending_delete: HashMap::new(),
            clear_all_pending: false,
            clear_all_attempt: None,
            clear_all_failed: false,
            sessions: HashMap::new(),
            suppressed: std::collections::HashSet::new(),
            active_claim: None,
            ended_sessions: std::collections::HashSet::new(),
        };
        if migrated {
            if let Ok(next) = migrate_file_on_disk(&path) {
                store.session_profile = next.epoch;
                store.file = next;
            }
        }
        store
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn read_disk_file(&self) -> Option<ResumeFile> {
        read_file_migrated(&self.path)
    }

    fn disk_or_fallback(&self) -> ResumeFile {
        self.read_disk_file().unwrap_or_else(|| {
            let mut file = self.file.clone();
            migrate_markers(&mut file);
            file
        })
    }

    fn add_local_active_token(&mut self, token: &str, session_id: u64) {
        let touched = now();
        self.file.active.insert(token.to_string(), touched);
        let owners = self
            .file
            .active_owners
            .entry(token.to_string())
            .or_default();
        if !owners.contains(&session_id) {
            owners.push(session_id);
        }
        sync_active_owner(&mut self.file.active_owner, token, owners);
        prune_active(
            &mut self.file.active,
            &mut self.file.active_owner,
            &mut self.file.active_owners,
        );
    }

    /// Persist an opaque active-session token and its owner under the shared
    /// file lock so another process clearing a large batch can pin this
    /// source's marker while only the originating session can claim it.
    /// Pending clears (selective and profile-wide) are committed in the same
    /// critical section: their durable generations must reach disk before the
    /// new session stamp is computed, even if the next normal progress save is
    /// skipped (for example while progress is in the near-end exclusion).
    fn register_active_token(&mut self, token: &str, session_id: u64) -> Option<ResumeFile> {
        let path = self.path.clone();
        let touched = now();
        let attempts: Vec<(String, ClearAttempt)> = self
            .pending_clear
            .iter()
            .map(|(key, attempt)| (key.clone(), attempt.clone()))
            .collect();
        let clear_all_pending = self.clear_all_pending;
        let clear_all_failed = self.clear_all_failed;
        let clear_all_attempt = self.clear_all_attempt.clone();
        let result = crate::file_lock::with_file_lock(&path, || {
            let mut state = parse_file(&path).unwrap_or_default();
            migrate_markers(&mut state);
            let clear_effect = if clear_all_pending {
                Self::apply_clear_all_reservation(
                    &mut state,
                    clear_all_failed,
                    clear_all_attempt.as_ref(),
                )
            } else {
                ClearAllEffect::None
            };
            let applied = Self::apply_selective_reservations(&mut state, &attempts);
            state.active.insert(token.to_string(), touched);
            let owners = state.active_owners.entry(token.to_string()).or_default();
            if !owners.contains(&session_id) {
                owners.push(session_id);
            }
            sync_active_owner(&mut state.active_owner, token, owners);
            prune_active(
                &mut state.active,
                &mut state.active_owner,
                &mut state.active_owners,
            );
            let active_snapshot = state.active.clone();
            prune_cleared(&mut state.cleared, &mut state.retired, &active_snapshot);
            let json = serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
            crate::paths::write_atomic(&path, &json).map_err(|error| error.to_string())?;
            Ok((state, clear_effect, applied))
        });
        match result {
            Ok((state, clear_effect, applied)) => {
                self.pending_clear.clear();
                if clear_all_pending {
                    self.clear_all_pending = false;
                    self.clear_all_attempt = None;
                    self.clear_all_failed = false;
                }
                self.apply_reservation_effects(&clear_effect, &applied);
                self.file = state.clone();
                for (key, (entry, _)) in &self.pending_set {
                    self.file.entries.insert(key.clone(), entry.clone());
                }
                for (key, _) in &self.pending_delete {
                    self.file
                        .entries
                        .retain(|stored, _| key_for(stored) != *key);
                    self.file
                        .generations
                        .retain(|stored, _| key_for(stored) != *key);
                }
                self.dirty = !self.pending_set.is_empty() || !self.pending_delete.is_empty();
                Some(state)
            }
            Err(_) => {
                self.add_local_active_token(token, session_id);
                None
            }
        }
    }

    fn apply_reservation_effects(
        &mut self,
        clear_effect: &ClearAllEffect,
        applied: &[(String, u64)],
    ) {
        let mut advanced_sequence: Vec<(u64, u64)> = Vec::new();
        for (key, next) in applied {
            if let Some(stamp) = self.sessions.get_mut(key) {
                if stamp.local_clear {
                    stamp.started_sequence = stamp.started_sequence.max(*next);
                    advanced_sequence.push((stamp.session_id, stamp.started_sequence));
                }
            }
        }
        for stamp in self.sessions.values_mut() {
            stamp.local_clear = false;
        }
        let mut advanced_profile: Vec<(u64, u64, u64)> = Vec::new();
        match clear_effect {
            ClearAllEffect::Whole(next) => {
                for stamp in self.sessions.values_mut() {
                    if stamp.local_clear_all {
                        stamp.profile_epoch = stamp.profile_epoch.max(*next);
                        stamp.started_sequence = stamp.started_sequence.max(*next);
                        advanced_profile.push((
                            stamp.session_id,
                            stamp.started_sequence,
                            stamp.profile_epoch,
                        ));
                    }
                }
            }
            ClearAllEffect::Reconcile { next, removed } => {
                for key in removed {
                    if let Some(stamp) = self.sessions.get_mut(key) {
                        if stamp.local_clear_all {
                            stamp.started_sequence = stamp.started_sequence.max(*next);
                            advanced_profile.push((
                                stamp.session_id,
                                stamp.started_sequence,
                                stamp.profile_epoch,
                            ));
                        }
                    }
                }
            }
            ClearAllEffect::None | ClearAllEffect::Discarded => {}
        }
        for stamp in self.sessions.values_mut() {
            stamp.local_clear_all = false;
        }
        // Queued progress recorded while storage was blocked carries a copy of
        // its session stamp; advance those copies with the successful commit
        // so the retry can still apply its own deferred set/delete.
        for (id, sequence) in &advanced_sequence {
            for (_, (_, stamp)) in self.pending_set.iter_mut() {
                if stamp.session_id == *id {
                    stamp.started_sequence = stamp.started_sequence.max(*sequence);
                }
            }
            for (_, stamp) in self.pending_delete.iter_mut() {
                if stamp.session_id == *id {
                    stamp.started_sequence = stamp.started_sequence.max(*sequence);
                }
            }
        }
        for (id, sequence, epoch) in &advanced_profile {
            for (_, (_, stamp)) in self.pending_set.iter_mut() {
                if stamp.session_id == *id {
                    stamp.started_sequence = stamp.started_sequence.max(*sequence);
                    stamp.profile_epoch = stamp.profile_epoch.max(*epoch);
                }
            }
            for (_, stamp) in self.pending_delete.iter_mut() {
                if stamp.session_id == *id {
                    stamp.started_sequence = stamp.started_sequence.max(*sequence);
                    stamp.profile_epoch = stamp.profile_epoch.max(*epoch);
                }
            }
        }
    }

    fn flush_clear_reservations(&mut self) -> std::io::Result<()> {
        if self.pending_clear.is_empty() && !self.clear_all_pending {
            return Ok(());
        }
        let path = self.path.clone();
        let attempts: Vec<(String, ClearAttempt)> = self
            .pending_clear
            .iter()
            .map(|(key, attempt)| (key.clone(), attempt.clone()))
            .collect();
        let clear_all_pending = self.clear_all_pending;
        let clear_all_failed = self.clear_all_failed;
        let clear_all_attempt = self.clear_all_attempt.clone();
        let result = crate::file_lock::with_file_lock(&path, || {
            let mut state = parse_file(&path).unwrap_or_default();
            let mut changed = migrate_markers(&mut state);
            let clear_effect = if clear_all_pending {
                let effect = Self::apply_clear_all_reservation(
                    &mut state,
                    clear_all_failed,
                    clear_all_attempt.as_ref(),
                );
                if !matches!(effect, ClearAllEffect::None | ClearAllEffect::Discarded) {
                    changed = true;
                }
                effect
            } else {
                ClearAllEffect::None
            };
            let applied = Self::apply_selective_reservations(&mut state, &attempts);
            if !applied.is_empty() {
                changed = true;
            }
            if changed {
                let active_snapshot = state.active.clone();
                prune_cleared(&mut state.cleared, &mut state.retired, &active_snapshot);
                let json =
                    serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
                crate::paths::write_atomic(&path, &json).map_err(|error| error.to_string())?;
            }
            Ok((state, clear_effect, applied))
        });
        match result {
            Ok((state, clear_effect, applied)) => {
                self.pending_clear.clear();
                if clear_all_pending {
                    self.clear_all_pending = false;
                    self.clear_all_attempt = None;
                    self.clear_all_failed = false;
                }
                self.apply_reservation_effects(&clear_effect, &applied);
                self.file = state;
                for (key, (entry, _)) in &self.pending_set {
                    self.file.entries.insert(key.clone(), entry.clone());
                }
                for (key, _) in &self.pending_delete {
                    self.file
                        .entries
                        .retain(|stored, _| key_for(stored) != *key);
                    self.file
                        .generations
                        .retain(|stored, _| key_for(stored) != *key);
                }
                self.dirty = !self.pending_set.is_empty() || !self.pending_delete.is_empty();
                Ok(())
            }
            Err(error) => {
                if self.clear_all_pending {
                    self.clear_all_failed = true;
                }
                Err(std::io::Error::other(error))
            }
        }
    }

    /// Release this window's current active token when its source turns over
    /// or its playback ends. A newer owner of the same token is never removed.
    fn release_active_claim(&mut self) {
        let Some((_key, token, session_id)) = self.active_claim.take() else {
            return;
        };
        let path = self.path.clone();
        let _ = crate::file_lock::with_file_lock(&path, || {
            let mut state = parse_file(&path).unwrap_or_default();
            let mut changed = migrate_markers(&mut state);
            let mut remaining = Vec::new();
            let mut owned_here = false;
            if let Some(list) = state.active_owners.get(&token) {
                owned_here = list.contains(&session_id);
                remaining = list
                    .iter()
                    .copied()
                    .filter(|owner| *owner != session_id && *owner != 0)
                    .collect();
                if owned_here && remaining.len() != list.len() {
                    changed = true;
                }
            }
            if owned_here {
                if remaining.is_empty() {
                    state.active.remove(&token);
                    state.active_owner.remove(&token);
                    state.active_owners.remove(&token);
                } else {
                    state.active_owners.insert(token.clone(), remaining.clone());
                    sync_active_owner(&mut state.active_owner, &token, &remaining);
                    let active_snapshot = state.active.clone();
                    prune_cleared(&mut state.cleared, &mut state.retired, &active_snapshot);
                }
            }
            if changed {
                let json =
                    serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
                crate::paths::write_atomic(&path, &json).map_err(|error| error.to_string())?;
            }
            Ok(())
        });
        let mut remaining = Vec::new();
        let mut owned_here = false;
        if let Some(list) = self.file.active_owners.get(&token) {
            owned_here = list.contains(&session_id);
            remaining = list
                .iter()
                .copied()
                .filter(|owner| *owner != session_id && *owner != 0)
                .collect();
        }
        if owned_here {
            if remaining.is_empty() {
                self.file.active.remove(&token);
                self.file.active_owner.remove(&token);
                self.file.active_owners.remove(&token);
            } else {
                self.file.active_owners.insert(token.clone(), remaining.clone());
                sync_active_owner(&mut self.file.active_owner, &token, &remaining);
            }
        }
    }

    fn session_stamp(&self, normalized: &str) -> SessionStamp {
        self.sessions.get(normalized).copied().unwrap_or(SessionStamp {
            started_sequence: self.session_started_sequence,
            profile_epoch: self.session_profile,
            session_id: 0,
            client_session: 0,
            local_clear: false,
            local_clear_all: false,
        })
    }

    fn session_allowed_in(
        &self,
        state: &ResumeFile,
        normalized: &str,
        stamp: SessionStamp,
        pending_clear_all: bool,
    ) -> bool {
        let required_profile = if pending_clear_all {
            state.epoch.max(state.sequence).saturating_add(1)
        } else {
            state.epoch
        };
        if stamp.profile_epoch < required_profile {
            // Only a session begun after this store's still-active pending
            // Clear all may use the local projected profile before commit.
            if !(pending_clear_all && stamp.local_clear_all) {
                return false;
            }
        }
        let token = token_for(normalized);
        if let Some(marker) = state.cleared.get(&token) {
            return stamp.started_sequence >= *marker;
        }
        if stamp.session_id != 0
            && state.active.contains_key(&token)
            && state
                .active_owners
                .get(&token)
                .map(|owners| owners.contains(&stamp.session_id))
                .unwrap_or(false)
        {
            // A clear while this source was active would have pinned its
            // marker; with no marker this originating live session was not
            // cleared. A fresh replay's owner cannot authorize an old window,
            // while a concurrent surviving window keeps its own owner.
            return true;
        }
        if stamp.started_sequence < state.retired {
            // The marker may have been discarded by the bound. Only a persisted
            // entry authored no later than this session proves it still owns
            // the source; anything else is uncertain and blocked.
            let entry_generation = state.generations.get(normalized).copied().unwrap_or(0);
            let entry_exists = state
                .entries
                .keys()
                .any(|stored| key_for(stored) == normalized);
            return entry_exists && entry_generation <= stamp.started_sequence;
        }
        true
    }

    fn entry_for<'a>(state: &'a ResumeFile, key: &str) -> Option<&'a ResumeEntry> {
        state
            .entries
            .iter()
            .find(|(stored, _)| key_for(stored) == key)
            .map(|(_, entry)| entry)
    }

    fn clear_attempt_superseded(state: &ResumeFile, key: &str, attempt: &ClearAttempt) -> bool {
        if state.epoch != attempt.baseline_epoch {
            return true;
        }
        let token = token_for(key);
        if state.cleared.get(&token).copied() != attempt.marker {
            return true;
        }
        Self::entry_for(state, key) != attempt.entry.as_ref()
    }

    fn clear_all_attempt_superseded(state: &ResumeFile, attempt: &ClearAllAttempt) -> bool {
        state.epoch != attempt.baseline_epoch
            || state.sequence != attempt.baseline_sequence
            || state.entries != attempt.entries
            || state.cleared != attempt.cleared
            || state.generations != attempt.generations
    }

    fn clear_all_attempt_next(attempt: &ClearAllAttempt) -> u64 {
        attempt
            .baseline_epoch
            .max(attempt.baseline_sequence)
            .saturating_add(1)
    }

    /// Reconcile a failed Clear all retry after another process changed only
    /// part of the profile. Untouched original entries are still cleared and
    /// marked so old sessions cannot recreate them; newer peer progress and
    /// removals stay exactly as the peer left them.
    fn reconcile_failed_clear_all(
        state: &mut ResumeFile,
        attempt: &ClearAllAttempt,
    ) -> (u64, Vec<String>) {
        let next = Self::clear_all_attempt_next(attempt);
        let mut removed = Vec::new();
        for (stored, original) in &attempt.entries {
            let normalized = key_for(stored);
            let token = token_for(&normalized);
            let current = Self::entry_for(state, &normalized).cloned();
            if current.as_ref() == Some(original) {
                state
                    .entries
                    .retain(|stored_key, _| key_for(stored_key) != normalized);
                state
                    .generations
                    .retain(|stored_key, _| key_for(stored_key) != normalized);
                let marker = state.cleared.get(&token).copied().unwrap_or(0);
                state.cleared.insert(token, marker.max(next));
                removed.push(normalized);
            } else if current.is_none() {
                // The peer removed this entry; keep it absent and make sure a
                // marker still blocks old pre-clear sessions from restoring it.
                let marker = state.cleared.get(&token).copied().unwrap_or(0);
                state.cleared.insert(token, marker.max(next));
            }
        }
        state.sequence = state.sequence.max(next);
        (next, removed)
    }

    fn apply_whole_clear_all(state: &mut ResumeFile, next: u64) {
        state.sequence = state.sequence.max(next);
        state.epoch = next;
        state.retired = 0;
        state.cleared.clear();
        state.entries.clear();
        state.generations.clear();
        state.active.clear();
        state.active_owner.clear();
        state.active_owners.clear();
    }

    fn apply_clear_all_reservation(
        state: &mut ResumeFile,
        failed: bool,
        attempt: Option<&ClearAllAttempt>,
    ) -> ClearAllEffect {
        if let Some(attempt) = attempt {
            if failed {
                if state.epoch > attempt.baseline_epoch {
                    return ClearAllEffect::Discarded;
                }
                if Self::clear_all_attempt_superseded(state, attempt) {
                    let (next, removed) = Self::reconcile_failed_clear_all(state, attempt);
                    return ClearAllEffect::Reconcile { next, removed };
                }
                let next = Self::clear_all_attempt_next(attempt);
                Self::apply_whole_clear_all(state, next);
                ClearAllEffect::Whole(next)
            } else {
                let next = state.epoch.max(state.sequence).saturating_add(1);
                Self::apply_whole_clear_all(state, next);
                ClearAllEffect::Whole(next)
            }
        } else {
            let next = state.epoch.max(state.sequence).saturating_add(1);
            Self::apply_whole_clear_all(state, next);
            ClearAllEffect::Whole(next)
        }
    }

    fn apply_selective_reservations(
        state: &mut ResumeFile,
        attempts: &[(String, ClearAttempt)],
    ) -> Vec<(String, u64)> {
        let valid: Vec<&(String, ClearAttempt)> = attempts
            .iter()
            .filter(|(key, attempt)| {
                !Self::clear_attempt_superseded(state, key, attempt)
            })
            .collect();
        if valid.is_empty() {
            return Vec::new();
        }
        let max_baseline = valid
            .iter()
            .map(|(_, attempt)| attempt.baseline_epoch.max(attempt.baseline_sequence))
            .max()
            .unwrap_or(0);
        let next = state
            .epoch
            .max(state.sequence)
            .max(max_baseline)
            .saturating_add(1);
        let mut applied = Vec::new();
        for (key, _) in valid {
            state.sequence = state.sequence.max(next);
            state.cleared.insert(token_for(key), next);
            state
                .entries
                .retain(|stored, _| key_for(stored) != *key);
            state
                .generations
                .retain(|stored, _| key_for(stored) != *key);
            applied.push((key.clone(), next));
        }
        applied
    }

    fn pending_clear_all_active(&self, state: &ResumeFile) -> bool {
        if !self.clear_all_pending {
            return false;
        }
        if !self.clear_all_failed {
            return true;
        }
        match &self.clear_all_attempt {
            Some(attempt) => !Self::clear_all_attempt_superseded(state, attempt),
            None => true,
        }
    }

    fn apply_pending(&self, state: &mut ResumeFile) {
        if self.clear_all_pending {
            let _ = Self::apply_clear_all_reservation(
                state,
                self.clear_all_failed,
                self.clear_all_attempt.as_ref(),
            );
        }
        let attempts: Vec<(String, ClearAttempt)> = self
            .pending_clear
            .iter()
            .map(|(key, attempt)| (key.clone(), attempt.clone()))
            .collect();
        let _ = Self::apply_selective_reservations(state, &attempts);
        for (key, stamp) in &self.pending_delete {
            if !self.session_allowed_in(state, key, *stamp, false) {
                continue;
            }
            state.entries.retain(|stored, _| key_for(stored) != *key);
            state.generations.retain(|stored, _| key_for(stored) != *key);
        }
        for (key, (entry, stamp)) in &self.pending_set {
            let normalized = key_for(key);
            if !self.session_allowed_in(state, &normalized, *stamp, false) {
                continue;
            }
            state.entries.retain(|stored, _| key_for(stored) != normalized);
            state.entries.insert(key.clone(), entry.clone());
            state
                .generations
                .insert(normalized, stamp.started_sequence);
        }
        // Drop stale entries from an inline/delayed disk copy or an old raw
        // write when their retained marker proves they predate the clear.
        let invalid: Vec<String> = state
            .entries
            .keys()
            .map(|key| key_for(key))
            .filter(|normalized| {
                state
                    .cleared
                    .get(&token_for(normalized))
                    .map(|required| {
                        state.generations.get(normalized).copied().unwrap_or(0) < *required
                    })
                    .unwrap_or(false)
            })
            .collect();
        state
            .entries
            .retain(|stored, _| !invalid.contains(&key_for(stored)));
        for key in invalid {
            state.generations.remove(&key);
        }
        let active_snapshot = state.active.clone();
        prune_cleared(&mut state.cleared, &mut state.retired, &active_snapshot);
    }

    /// The latest persisted view with this store's unsaved changes overlaid.
    fn merged_view(&self) -> ResumeFile {
        let mut state = self.disk_or_fallback();
        self.apply_pending(&mut state);
        state
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        self.flush_clear_reservations()?;
        if !self.dirty {
            return Ok(());
        }
        let path = self.path.clone();
        let result = crate::file_lock::with_file_lock(&path, || {
            let mut state = parse_file(&path).unwrap_or_default();
            migrate_markers(&mut state);
            self.apply_pending(&mut state);
            let json = serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
            crate::paths::write_atomic(&path, &json).map_err(|error| error.to_string())?;
            Ok(state)
        });
        let next = match result {
            Ok(next) => next,
            Err(error) => {
                if self.clear_all_pending && self.dirty {
                    self.clear_all_failed = true;
                }
                return Err(std::io::Error::other(error));
            }
        };
        self.file = next;
        self.dirty = false;
        self.pending_set.clear();
        self.pending_clear.clear();
        self.pending_delete.clear();
        self.clear_all_pending = false;
        self.clear_all_attempt = None;
        self.clear_all_failed = false;
        Ok(())
    }

    pub fn point_for(&self, path: &str) -> Option<f64> {
        let target = key_for(path);
        let state = self.merged_view();
        if let Some(entry) = state.entries.get(&target) {
            return resume_point(entry);
        }
        // A legacy file may hold the same path with another slash or casing.
        state
            .entries
            .iter()
            .find(|(stored, _)| key_for(stored) == target)
            .and_then(|(_, entry)| resume_point(entry))
    }

    /// The stored position and duration of a source, when there is a point.
    pub fn entry(&self, path: &str) -> Option<(f64, f64)> {
        let state = self.merged_view();
        let entry = Self::entry_for(&state, &key_for(path))?;
        resume_point(entry).map(|position| (position, entry.duration))
    }

    /// Start a fresh playback session for this source (local file, URL or
    /// helper job). The stamp captures both clear scopes and a unique owner.
    pub fn begin_session(&mut self, path: &str) {
        self.begin_session_for(path, None);
    }

    pub fn begin_session_for(&mut self, path: &str, client_session: Option<u64>) {
        let key = key_for(path);
        if client_session.is_some() {
            if let Some((previous, _, _)) = &self.active_claim {
                if previous != &key {
                    self.ended_sessions.insert(previous.clone());
                }
            }
        }
        self.release_active_claim();
        self.suppressed.remove(&key);
        self.ended_sessions.remove(&key);
        let session_id = new_session_id();
        let token = token_for(&key);
        let registered = self.register_active_token(&token, session_id);
        let (state, committed) = match registered {
            Some(state) => (state, true),
            None => (self.disk_or_fallback(), false),
        };
        let stamp = SessionStamp {
            started_sequence: state.sequence,
            profile_epoch: state.epoch,
            session_id,
            client_session: client_session.unwrap_or(0),
            local_clear: !committed && self.pending_clear.contains_key(&key),
            local_clear_all: !committed && self.clear_all_pending,
        };
        self.session_profile = state.epoch;
        self.session_started_sequence = state.sequence;
        self.sessions.insert(key.clone(), stamp);
        self.active_claim = Some((key, token, session_id));
    }

    /// This window's playback session for a source; 0 when it never played it.
    pub fn session_id(&self, path: &str) -> u64 {
        self.session_stamp(&key_for(path)).session_id
    }

    /// Every session that plays this source now, other windows included.
    pub fn live_sessions(&self, path: &str) -> Vec<u64> {
        let key = key_for(path);
        let mut live = self
            .disk_or_fallback()
            .active_owners
            .remove(&token_for(&key))
            .unwrap_or_default();
        let own = self.session_id(path);
        if own != 0 && !live.contains(&own) {
            live.push(own);
        }
        live
    }

    /// End this window's current playback session and release its claim.
    pub fn end_session(&mut self) {
        if let Some((key, _, _)) = self.active_claim.clone() {
            self.ended_sessions.insert(key);
        }
        self.release_active_claim();
    }

    /// Can this process's current session write progress for this source?
    pub fn progress_allowed(&self, path: &str) -> bool {
        let key = key_for(path);
        if self.suppressed.contains(&key) || self.ended_sessions.contains(&key) {
            return false;
        }
        let state = self.disk_or_fallback();
        let stamp = self.session_stamp(&key);
        let pending_clear_all = self.pending_clear_all_active(&state);
        self.session_allowed_in(&state, &key, stamp, pending_clear_all)
    }

    /// As above, additionally binding a page command to the client playback
    /// session that issued it when one is supplied.
    pub fn progress_allowed_for(&self, path: &str, client_session: Option<u64>) -> bool {
        if let Some(client) = client_session {
            let key = key_for(path);
            let stamp = self.session_stamp(&key);
            if stamp.session_id == 0 || stamp.client_session != client {
                return false;
            }
        }
        self.progress_allowed(path)
    }

    /// Explicit Start over releases suppression only for the originating live
    /// playback session; timers, exits or stale actions cannot imply a restart.
    pub fn restart_session(&mut self, path: &str, client_session: Option<u64>) -> bool {
        let Some(client) = client_session else {
            return false;
        };
        let key = key_for(path);
        let stamp = self.session_stamp(&key);
        if stamp.session_id == 0 || stamp.client_session != client || self.ended_sessions.contains(&key) {
            return false;
        }
        self.begin_session_for(path, Some(client));
        true
    }

    /// Validate a playback completion before removing its fallback entry. A
    /// stale window finishing an old session must not delete a newer replay.
    pub fn complete_session(&mut self, path: &str, client_session: Option<u64>) -> bool {
        if !self.progress_allowed_for(path, client_session) {
            return false;
        }
        self.clear(path)
    }

    /// Record a position. Returns true when the stored data changed.
    pub fn record(&mut self, path: &str, position: f64, duration: f64) -> bool {
        if path.trim().is_empty() || !position.is_finite() || !duration.is_finite() {
            return false;
        }
        let _ = self.flush_clear_reservations();
        let key = key_for(path);
        if position <= MIN_POSITION || is_finished(position, duration) {
            let stamp = self.session_stamp(&key);
            let pending = self.pending_set.remove(&key).is_some();
            let removed = self.remove_from_memory(&key);
            // With no local entry to remove this record is a no-op, not a
            // deletion intention. Never leave a deferred delete behind.
            if removed || pending {
                self.pending_delete.insert(key, stamp);
                self.dirty = true;
            }
            return removed || pending;
        }
        let stamp = self.session_stamp(&key);
        let next = ResumeEntry {
            position,
            duration,
            updated: now(),
        };
        let changed = self.file.entries.get(&key) != Some(&next)
            || !self.file.entries.contains_key(&key)
            || !self.pending_set.contains_key(&key);
        self.remove_from_memory(&key);
        self.file.entries.insert(key.clone(), next.clone());
        self.pending_delete.remove(&key);
        self.pending_set.insert(key, (next, stamp));
        self.dirty = true;
        changed
    }

    /// Record progress only if this process's session is not older than the
    /// latest clear of the source. Returns true when a record was applied.
    pub fn record_for_session(&mut self, path: &str, position: f64, duration: f64) -> bool {
        if !self.progress_allowed(path) {
            return false;
        }
        self.record(path, position, duration)
    }

    fn remove_from_memory(&mut self, target: &str) -> bool {
        let before = self.file.entries.len();
        self.file.entries.retain(|stored, _| key_for(stored) != target);
        self.file.entries.len() != before
    }

    pub fn clear(&mut self, path: &str) -> bool {
        let target = key_for(path);
        let baseline = self.disk_or_fallback();
        let attempt = ClearAttempt {
            baseline_sequence: baseline.sequence,
            baseline_epoch: baseline.epoch,
            marker: baseline.cleared.get(&token_for(&target)).copied(),
            entry: Self::entry_for(&baseline, &target).cloned(),
        };
        self.suppressed.insert(target.clone());
        let removed = self.remove_from_memory(&target);
        let pending = self.pending_set.remove(&target).is_some();
        self.pending_delete.remove(&target);
        self.pending_clear.insert(target, attempt);
        self.dirty = true;
        // A source may exist only on disk (another window added it); saving
        // still deletes it and raises its clear generation.
        removed || pending || !path.trim().is_empty()
    }

    /// Remove every resume entry, including entries that only exist in the
    /// legacy resume file, and invalidate every session that predates this
    /// clear through a profile-wide generation without storing source names.
    pub fn clear_all(&mut self) -> usize {
        let known = self.merged_view();
        let baseline = self.disk_or_fallback();
        let removed = known.entries.len();
        for key in known.entries.keys() {
            let normalized = key_for(key);
            self.suppressed.insert(normalized);
        }
        self.file.entries.clear();
        self.file.cleared.clear();
        self.file.generations.clear();
        self.file.active.clear();
        self.file.active_owner.clear();
        self.file.active_owners.clear();
        self.pending_set.clear();
        self.pending_delete.clear();
        self.pending_clear.clear();
        self.clear_all_pending = true;
        self.clear_all_failed = false;
        self.clear_all_attempt = Some(ClearAllAttempt {
            baseline_sequence: baseline.sequence,
            baseline_epoch: baseline.epoch,
            entries: baseline.entries,
            cleared: baseline.cleared,
            generations: baseline.generations,
        });
        self.dirty = true;
        removed
    }

    /// Block delayed same-process writes for a source that was playing when
    /// Clear all ran, without writing its name anywhere.
    pub fn suppress_active(&mut self, path: &str) {
        self.suppressed.insert(key_for(path));
    }

    /// Is this path's progress cleared and therefore blocked from delayed
    /// engine/page writes until it is loaded again?
    #[allow(dead_code)]
    pub fn is_suppressed(&self, path: &str) -> bool {
        self.suppressed.contains(&key_for(path))
    }

    /// A fresh load of this path starts a new playback session; allow its
    /// progress to be recorded again.
    #[allow(dead_code)]
    pub fn unsuppress(&mut self, path: &str) {
        self.begin_session(path);
    }

    /// Keep the newest MAX_ENTRIES entries.
    pub fn prune(&mut self) {
        if self.file.entries.len() <= MAX_ENTRIES {
            return;
        }
        let mut ordered: Vec<(String, u64)> = self
            .file
            .entries
            .iter()
            .map(|(key, entry)| (key.clone(), entry.updated))
            .collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1));
        let keep: std::collections::HashSet<String> =
            ordered.into_iter().take(MAX_ENTRIES).map(|(k, _)| k).collect();
        let removed: Vec<String> = self
            .file
            .entries
            .keys()
            .filter(|key| !keep.contains(*key))
            .cloned()
            .collect();
        let had_removed = !removed.is_empty();
        self.file.entries.retain(|key, _| keep.contains(key));
        for key in removed {
            let normalized = key_for(&key);
            self.pending_set.remove(&normalized);
            let stamp = self.session_stamp(&normalized);
            self.pending_delete.insert(normalized, stamp);
        }
        if had_removed {
            self.dirty = true;
        }
    }

    #[cfg(test)]
    pub fn entries(&self) -> &HashMap<String, ResumeEntry> {
        &self.file.entries
    }
}

pub fn load_store() -> ResumeStore {
    ResumeStore::load(crate::paths::resume_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(position: f64, duration: f64) -> ResumeEntry {
        ResumeEntry { position, duration, updated: 0 }
    }

    #[test]
    fn resume_needs_a_real_position_and_not_the_end() {
        assert_eq!(resume_point(&entry(0.0, 100.0)), None);
        assert_eq!(resume_point(&entry(2.9, 100.0)), None);
        assert_eq!(resume_point(&entry(3.0, 100.0)), Some(3.0));
        assert_eq!(resume_point(&entry(80.0, 100.0)), Some(80.0));
        assert_eq!(resume_point(&entry(86.0, 100.0)), None);
        assert_eq!(resume_point(&entry(95.0, 100.0)), None);
        assert_eq!(resume_point(&entry(10.0, 0.0)), None);
    }

    #[test]
    fn keys_ignore_case_and_slashes() {
        assert_eq!(key_for(r"C:\Media\Film.MKV"), key_for("c:/media/film.mkv"));
    }

    #[test]
    fn recording_clears_near_the_end() {
        let dir = std::env::temp_dir().join(format!("goose-resume-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path.clone());
        assert!(store.record(r"C:\x\a.mkv", 42.0, 100.0));
        assert_eq!(store.point_for(r"C:\x\a.mkv"), Some(42.0));
        assert!(store.record(r"C:\x\a.mkv", 90.0, 100.0));
        assert_eq!(store.point_for(r"C:\x\a.mkv"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_then_loading_keeps_the_position() {
        let dir = std::env::temp_dir().join(format!("goose-resume-save-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let mut store = ResumeStore::load(path.clone());
            store.record(r"C:\x\b.mkv", 60.0, 600.0);
            store.save().unwrap();
        }
        let store = ResumeStore::load(path.clone());
        assert_eq!(store.point_for(r"C:\x\b.mkv"), Some(60.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_a_position_survives_a_save() {
        let dir = std::env::temp_dir().join(format!("goose-resume-clear-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path.clone());
        store.record(r"C:\x\c.mkv", 30.0, 300.0);
        store.save().unwrap();
        // The page's "Start over" / end-of-file path clears it; a save must
        // not merge the copy still on disk back in.
        assert!(store.clear(r"C:\x\c.mkv"));
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\c.mkv"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recording_near_the_end_clears_the_saved_position() {
        let dir = std::env::temp_dir().join(format!("goose-resume-end-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path.clone());
        store.record(r"C:\x\d.mkv", 30.0, 100.0);
        store.save().unwrap();
        // Watching to the end removes the entry; the merge must not restore it.
        assert!(store.record(r"C:\x\d.mkv", 99.0, 100.0));
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\d.mkv"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_windows_saving_keep_each_others_positions() {
        let dir = std::env::temp_dir().join(format!("goose-resume-merge-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        // Both windows load the same (empty) file, like two app processes.
        let mut first = ResumeStore::load(path.clone());
        let mut second = ResumeStore::load(path.clone());
        first.record(r"C:\x\one.mkv", 30.0, 300.0);
        first.save().unwrap();
        // The second store never saw that entry; its save must keep it.
        second.record(r"C:\x\two.mkv", 90.0, 300.0);
        second.save().unwrap();
        let merged = ResumeStore::load(path.clone());
        assert_eq!(merged.point_for(r"C:\x\one.mkv"), Some(30.0));
        assert_eq!(merged.point_for(r"C:\x\two.mkv"), Some(90.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_all_is_not_undone_by_a_stale_second_window_save() {
        let dir = std::env::temp_dir().join(format!("goose-resume-bulk-cross-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(r"C:\x\a.mkv", 45.0, 100.0);
            seed.record(r"C:\x\b.mkv", 30.0, 100.0);
            seed.save().unwrap();
        }
        let mut stale_window = ResumeStore::load(path.clone());
        let mut clearing_window = ResumeStore::load(path.clone());
        clearing_window.clear_all();
        clearing_window.save().unwrap();
        // A stale window's old session cannot write after the bulk clear.
        stale_window.record(r"C:\x\c.mkv", 50.0, 100.0);
        stale_window.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\a.mkv"), None, "bulk clear is not undone");
        assert_eq!(reloaded.point_for(r"C:\x\b.mkv"), None);
        assert_eq!(reloaded.point_for(r"C:\x\c.mkv"), None, "the pre-clear session is blocked");
        // A genuine fresh load after the clear saves new progress normally.
        stale_window.begin_session(r"C:\x\c.mkv");
        assert!(stale_window.record_for_session(r"C:\x\c.mkv", 50.0, 100.0));
        stale_window.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\a.mkv"), None, "bulk clear is not undone");
        assert_eq!(reloaded.point_for(r"C:\x\b.mkv"), None);
        assert_eq!(reloaded.point_for(r"C:\x\c.mkv"), Some(50.0), "fresh progress is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_one_source_removes_normalized_and_legacy_spellings() {
        let dir = std::env::temp_dir().join(format!("goose-resume-one-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            r#"{
              "entries": {
                "C:/Media/A.MKV": { "position": 45.0, "duration": 100.0, "updated": 2 },
                "c:\\media\\b.mkv": { "position": 30.0, "duration": 100.0, "updated": 1 },
                "c:\\legacy\\only.mkv": { "position": 20.0, "duration": 100.0, "updated": 1 }
              }
            }"#,
        )
        .unwrap();
        let mut store = ResumeStore::load(path.clone());
        assert_eq!(store.point_for(r"C:\Media\A.mkv"), Some(45.0));
        assert!(store.clear(r"c:\media\a.mkv"));
        assert_eq!(store.point_for(r"C:\Media\A.mkv"), None);
        assert_eq!(store.point_for(r"C:\Media\B.mkv"), Some(30.0));
        assert_eq!(store.point_for(r"C:\Legacy\Only.mkv"), Some(20.0));
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\Media\A.mkv"), None);
        assert_eq!(reloaded.point_for(r"C:\Media\B.mkv"), Some(30.0));
        assert_eq!(reloaded.point_for(r"C:\Legacy\Only.mkv"), Some(20.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_all_removes_legacy_entries_and_does_not_merge_disk_back() {
        let dir = std::env::temp_dir().join(format!("goose-resume-all-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            r#"{"entries": {
              "c:\\legacy\\only.mkv": { "position": 20.0, "duration": 100.0, "updated": 1 },
              "c:\\media\\b.mkv": { "position": 30.0, "duration": 100.0, "updated": 2 }
            }}"#,
        )
        .unwrap();
        let mut store = ResumeStore::load(path.clone());
        assert_eq!(store.clear_all(), 2);
        // Another window adds a fresh entry to disk after this store loaded.
        std::fs::write(
            &path,
            r#"{"entries": {
              "c:\\legacy\\only.mkv": { "position": 20.0, "duration": 100.0, "updated": 1 },
              "c:\\other\\window.mkv": { "position": 40.0, "duration": 100.0, "updated": 3 }
            }}"#,
        )
        .unwrap();
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert!(reloaded.entries().is_empty(), "clear all leaves no resume entries at all");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_clear_save_keeps_the_removal_for_the_next_save() {
        let dir = std::env::temp_dir().join(format!("goose-resume-fail-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(r"C:\x\a.mkv", 42.0, 100.0);
            seed.record(r"C:\x\b.mkv", 30.0, 100.0);
            seed.save().unwrap();
        }
        let mut store = ResumeStore::load(path.clone());
        assert!(store.clear(r"C:\x\a.mkv"));
        // Make the atomic write fail by blocking its temporary path with a directory.
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(store.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        // A later save (even after a record) must not bring the erased entry back.
        assert!(store.record(r"C:\x\b.mkv", 35.0, 100.0));
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\a.mkv"), None);
        assert_eq!(reloaded.point_for(r"C:\x\b.mkv"), Some(35.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_delayed_disk_write_does_not_restore_an_erased_progress() {
        let dir = std::env::temp_dir().join(format!("goose-resume-delay-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(r"C:\x\a.mkv", 45.0, 100.0);
            seed.record(r"C:\x\b.mkv", 30.0, 100.0);
            seed.save().unwrap();
        }
        let mut store = ResumeStore::load(path.clone());
        assert!(store.clear(r"C:\x\a.mkv"));
        store.save().unwrap();
        // A delayed write (another window or an old flush) puts A's old progress
        // back on disk, along with a new entry from another window.
        std::fs::write(
            &path,
            r#"{"entries": {
              "c:\\x\\a.mkv": { "position": 45.0, "duration": 100.0, "updated": 1 },
              "c:\\x\\b.mkv": { "position": 30.0, "duration": 100.0, "updated": 1 },
              "c:\\x\\c.mkv": { "position": 60.0, "duration": 100.0, "updated": 2 }
            }, "cleared": { "c:\\x\\a.mkv": 1 }}"#,
        )
        .unwrap();
        assert!(store.record(r"C:\x\b.mkv", 35.0, 100.0));
        store.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\a.mkv"), None, "the erased progress is not restored");
        assert_eq!(reloaded.point_for(r"C:\x\b.mkv"), Some(35.0));
        assert_eq!(reloaded.point_for(r"C:\x\c.mkv"), Some(60.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleared_sources_block_delayed_writes_until_loaded_again() {
        let dir = std::env::temp_dir().join(format!("goose-resume-suppress-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path);
        store.clear(r"C:\x\a.mkv");
        assert!(store.is_suppressed(r"C:\X\A.MKV"));
        assert!(!store.is_suppressed(r"C:\x\b.mkv"));
        store.unsuppress(r"C:\x\b.mkv");
        assert!(store.is_suppressed(r"C:\x\a.mkv"), "another file's load does not release it");
        store.unsuppress(r"C:\x\a.mkv");
        assert!(!store.is_suppressed(r"C:\x\a.mkv"));
        // Reaching the start or end clears the entry without suppressing future saves.
        store.record(r"C:\x\c.mkv", 1.0, 100.0);
        assert!(!store.is_suppressed(r"C:\x\c.mkv"));
        store.record(r"C:\x\c.mkv", 99.0, 100.0);
        assert!(!store.is_suppressed(r"C:\x\c.mkv"));

        // Clear all suppresses the entries that existed, not a brand-new URL
        // or file opened afterwards.
        store.record(r"C:\x\c.mkv", 30.0, 100.0);
        store.save().unwrap();
        store.clear_all();
        assert!(store.is_suppressed(r"C:\x\c.mkv"), "an existing cleared entry is suppressed");
        assert!(!store.is_suppressed("http://127.0.0.1:9/new.mkv"), "a new URL is not suppressed");
        store.unsuppress(r"C:\x\b.mkv");
        assert!(!store.is_suppressed(r"C:\x\b.mkv"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_second_window_save_cannot_restore_a_cleared_entry() {
        let dir = std::env::temp_dir().join(format!("goose-resume-cross-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(r"C:\x\a.mkv", 45.0, 100.0);
            seed.save().unwrap();
        }
        // Window B caches A at 45 seconds, like a second process at startup.
        let mut window_b = ResumeStore::load(path.clone());
        assert_eq!(window_b.point_for(r"C:\x\a.mkv"), Some(45.0));
        // Window A clears A and saves.
        let mut window_a = ResumeStore::load(path.clone());
        assert!(window_a.clear(r"C:\x\a.mkv"));
        window_a.save().unwrap();
        // B has a fresh read of A (none) and then saves its own B progress.
        assert_eq!(window_b.point_for(r"C:\x\a.mkv"), None, "fresh disk read sees the clear");
        assert!(window_b.record(r"C:\x\b.mkv", 30.0, 100.0));
        window_b.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\a.mkv"), None, "stale cached A is not restored");
        assert_eq!(reloaded.point_for(r"C:\x\b.mkv"), Some(30.0));

        // The reverse writer order also keeps both intentions: B's progress
        // persists, then A's clear removes only A.
        let mut b2 = ResumeStore::load(path.clone());
        let mut a2 = ResumeStore::load(path.clone());
        b2.record(r"C:\x\c.mkv", 40.0, 100.0);
        b2.save().unwrap();
        assert!(a2.clear(r"C:\x\b.mkv"));
        a2.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(r"C:\x\a.mkv"), None);
        assert_eq!(reloaded.point_for(r"C:\x\b.mkv"), None, "the later clear wins for B");
        assert_eq!(reloaded.point_for(r"C:\x\c.mkv"), Some(40.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn older_session_cannot_undo_clear_in_either_order_and_fresh_load_is_allowed() {
        let dir = std::env::temp_dir().join(format!("goose-resume-epoch-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(r"C:\x\a.mkv", 45.0, 100.0);
            seed.record(r"C:\x\b.mkv", 30.0, 100.0);
            seed.save().unwrap();
        }
        // Clear first, then a stale window saves.
        let mut old = ResumeStore::load(path.clone());
        old.begin_session(r"C:\x\a.mkv");
        old.begin_session(r"C:\x\b.mkv");
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(r"C:\x\a.mkv");
        clearing.save().unwrap();
        assert!(!old.progress_allowed(r"C:\x\a.mkv"));
        assert!(old.progress_allowed(r"C:\x\x\b.mkv") || old.progress_allowed(r"C:\x\b.mkv"));
        assert!(!old.record_for_session(r"C:\x\a.mkv", 44.0, 100.0));
        old.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(r"C:\x\a.mkv"), None);
        assert_eq!(disk.point_for(r"C:\x\b.mkv"), Some(30.0));

        // Stale save first, then clear: the later clear still wins.
        let mut old2 = ResumeStore::load(path.clone());
        old2.begin_session(r"C:\x\a.mkv");
        assert!(old2.record_for_session(r"C:\x\a.mkv", 45.0, 100.0));
        old2.save().unwrap();
        let mut clearing2 = ResumeStore::load(path.clone());
        clearing2.clear(r"C:\x\a.mkv");
        clearing2.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(r"C:\x\a.mkv"), None);

        // A genuine fresh load after the clear starts a new session.
        old2.begin_session(r"C:\x\a.mkv");
        assert!(old2.progress_allowed(r"C:\x\a.mkv"));
        assert!(old2.record_for_session(r"C:\x\a.mkv", 27.0, 100.0));
        old2.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(r"C:\x\a.mkv"), Some(27.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_all_blocks_every_old_session_and_replay_keeps_newer_progress() {
        let dir = std::env::temp_dir().join(format!("goose-resume-replay-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(r"C:\x\a.mkv", 45.0, 100.0);
            seed.record(r"C:\x\b.mkv", 30.0, 100.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.begin_session(r"C:\x\a.mkv");
        old.begin_session(r"C:\x\b.mkv");
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear_all();
        clearing.save().unwrap();
        assert!(!old.progress_allowed(r"C:\x\a.mkv"));
        assert!(!old.progress_allowed(r"C:\x\b.mkv"));
        assert!(!old.record_for_session(r"C:\x\a.mkv", 44.0, 100.0));
        old.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(r"C:\x\a.mkv"), None);

        // A new URL opened after clear-all starts a fresh session.
        let brand_new = "http://127.0.0.1:9/new.mkv";
        assert!(!old.progress_allowed(brand_new), "no pre-clear session can write");
        old.begin_session(brand_new);
        assert!(old.progress_allowed(brand_new));

        // Fresh playback of B then A in the old process creates newer progress.
        old.begin_session(r"C:\x\b.mkv");
        assert!(old.record_for_session(r"C:\x\b.mkv", 18.0, 100.0));
        old.begin_session(r"C:\x\a.mkv");
        assert!(old.record_for_session(r"C:\x\a.mkv", 27.0, 100.0));
        old.save().unwrap();
        let fresh = ResumeStore::load(path.clone());
        assert_eq!(fresh.point_for(r"C:\x\a.mkv"), Some(27.0));
        assert_eq!(fresh.point_for(r"C:\x\b.mkv"), Some(18.0));

        // Window 1 (which cleared) reads the newer A progress and saving its B
        // at 19 s must not erase A from the file.
        assert_eq!(clearing.point_for(r"C:\x\a.mkv"), Some(27.0));
        clearing.begin_session(r"C:\x\b.mkv");
        assert!(clearing.record_for_session(r"C:\x\b.mkv", 19.0, 100.0));
        clearing.save().unwrap();
        let final_disk = ResumeStore::load(path.clone());
        assert_eq!(final_disk.point_for(r"C:\x\a.mkv"), Some(27.0));
        assert_eq!(final_disk.point_for(r"C:\x\b.mkv"), Some(19.0));

        // A newly started process follows the current profile generation;
        // its fresh load is allowed, while the pre-clear session above stayed blocked.
        let mut restarted = ResumeStore::load(path.clone());
        assert!(restarted.progress_allowed(r"C:\x\a.mkv"));
        restarted.begin_session(r"C:\x\a.mkv");
        assert!(restarted.progress_allowed(r"C:\x\a.mkv"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_markers_are_opaque_bounded_and_clear_all_blocks_old_sessions() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-private-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let private_file = r"C:\Users\Example\Secret Folder\Private Film.mkv";
        let private_url = "https://example.invalid/watch/PrivateEpisode?item=SyntheticMarker";
        let kept = r"C:\Users\Example\Kept Film.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.begin_session(private_file);
            seed.record_for_session(private_file, 25.0, 75.0);
            seed.begin_session(private_url);
            seed.record_for_session(private_url, 25.0, 75.0);
            seed.begin_session(kept);
            seed.record_for_session(kept, 30.0, 75.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.begin_session(private_file);
        old.begin_session(private_url);
        old.begin_session(kept);
        let mut selective = ResumeStore::load(path.clone());
        selective.clear(private_file);
        selective.clear(private_url);
        selective.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
        for secret in ["private film", "secret folder", "privateepisode", "syntheticmarker", "example.invalid"] {
            assert!(!text.contains(secret), "the active file names a deleted source: {secret}");
        }
        assert!(!old.record_for_session(private_file, 20.0, 75.0), "the old selective session is rejected");
        assert!(!old.record_for_session(private_url, 20.0, 75.0), "the old URL session is rejected");
        assert!(old.record_for_session(kept, 31.0, 75.0), "an unrelated source still saves");
        old.begin_session(private_file);
        assert!(old.record_for_session(private_file, 21.0, 75.0), "a fresh load starts a new session");
        old.save().unwrap();

        // A long history of selective clears stays bounded and opaque.
        for index in 0..530 {
            selective.clear(&format!(r"C:\Users\Example\Very Secret\Gone {index}.mkv"));
        }
        selective.save().unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let markers = raw["cleared"].as_object().unwrap();
        assert!(markers.len() <= 500, "cleared markers are bounded: {}", markers.len());
        for key in markers.keys() {
            assert!(!key.contains("secret") && !key.contains("example"), "marker is opaque: {key}");
        }

        let mut clearing_all = ResumeStore::load(path.clone());
        assert!(clearing_all.clear_all() >= 1);
        clearing_all.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lower = text.to_lowercase();
        for secret in [
            "private film", "privateepisode", "syntheticmarker", "example.invalid",
            "kept film", "very secret", "gone ",
        ] {
            assert!(!lower.contains(secret), "clear all kept a deleted source name: {secret}");
        }
        let raw: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(raw["entries"].as_object().unwrap().is_empty());
        assert!(raw["cleared"].as_object().unwrap().is_empty(), "clear all leaves no source markers");
        assert!(raw["generations"].as_object().unwrap().is_empty());
        let profile_epoch = raw["epoch"].as_u64().expect("clear all advances a profile-wide generation");
        assert!(profile_epoch > 0);
        assert!(!old.progress_allowed("https://example.invalid/brand-new?q=1"), "every old session is blocked");
        old.begin_session("https://example.invalid/brand-new?q=1");
        assert!(old.progress_allowed("https://example.invalid/brand-new?q=1"), "new playback is allowed");

        // Another save and a restart do not bring any deleted source back.
        let mut later = ResumeStore::load(path.clone());
        later.begin_session(kept);
        assert!(later.record_for_session(kept, 19.0, 75.0));
        later.save().unwrap();
        let reloaded = ResumeStore::load(path.clone());
        assert_eq!(reloaded.point_for(kept), Some(19.0));
        assert_eq!(reloaded.point_for(private_file), None);
        let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
        for secret in ["private film", "privateepisode", "syntheticmarker", "example.invalid"] {
            assert!(!text.contains(secret), "a later save restored a deleted source name: {secret}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_readable_clear_markers_are_migrated_and_still_protect_sessions() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-migrate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            r#"{
              "entries": {},
              "cleared": {
                "C:\\Users\\Example\\Secret Film.mkv": 1,
                "https:\\\\example.invalid\\watch\\Private?q=SyntheticMarker": 1
              },
              "generations": {}
            }"#,
        )
        .unwrap();
        let mut store = ResumeStore::load(path.clone());
        let lower = std::fs::read_to_string(&path).unwrap().to_lowercase();
        for secret in ["secret film", "example.invalid", "syntheticmarker"] {
            assert!(!lower.contains(secret), "legacy readable marker remained after load: {secret}");
        }
        assert!(!store.progress_allowed(r"C:\Users\Example\Secret Film.mkv"), "migrated marker still blocks");
        store.begin_session(r"C:\Users\Example\Secret Film.mkv");
        assert!(store.progress_allowed(r"C:\Users\Example\Secret Film.mkv"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_no_op_end_record_and_a_stale_delete_do_not_erase_a_fresh_replay() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-pending-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        let c = r"C:\x\c.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        // Window 2 opens B below three seconds with no saved entry. This is
        // not a deletion intention and must not leave a deferred delete.
        let mut window2 = ResumeStore::load(path.clone());
        let mut window1 = ResumeStore::load(path.clone());
        window2.begin_session(b);
        assert!(!window2.record_for_session(b, 1.0, 75.0));
        // Window 1 genuinely reopens B at 27 s and saves it.
        window1.begin_session(b);
        assert!(window1.record_for_session(b, 27.0, 75.0));
        window1.save().unwrap();
        // Window 2 switches to C at 21 s and saves; B must survive.
        window2.begin_session(c);
        assert!(window2.record_for_session(c, 21.0, 75.0));
        window2.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(45.0));
        assert_eq!(disk.point_for(b), Some(27.0), "a stale no-op delete erased B");
        assert_eq!(disk.point_for(c), Some(21.0));

        // An end-of-file delete queued by an older session is checked against
        // the same clear generation as writes, including when its save retries.
        let mut older = ResumeStore::load(path.clone());
        older.begin_session(b);
        assert!(older.record_for_session(b, 74.9, 75.0), "watching to the end queues a delete");
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(older.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(b);
        clearing.save().unwrap();
        let mut replay = ResumeStore::load(path.clone());
        replay.begin_session(b);
        assert!(replay.record_for_session(b, 27.0, 75.0));
        replay.save().unwrap();
        older.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(b), Some(27.0), "the stale delete erased the fresh replay");

        // A current session's genuine end-of-file delete still removes B.
        let mut current = ResumeStore::load(path.clone());
        current.begin_session(b);
        assert!(current.record_for_session(b, 74.9, 75.0));
        current.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(b), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn url_sources_keep_case_and_query_while_files_still_normalize() {
        let first = "http://127.0.0.1:9/B.mkv?Item=Upper";
        let second = "http://127.0.0.1:9/b.mkv?Item=Lower";
        assert_ne!(key_for(first), key_for(second));
        assert_eq!(key_for(first), first);
        assert_eq!(key_for(r"C:\Media\Film.MKV"), key_for("c:/media/film.mkv"));
    }

    #[test]
    fn clear_all_stays_bound_to_each_session_after_loading_another_source() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-session-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        let url = "https://example.invalid/watch?Item=A";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.begin_session(a);
            seed.record_for_session(a, 45.0, 75.0);
            seed.begin_session(url);
            seed.record_for_session(url, 25.0, 75.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.begin_session(a);
        old.begin_session(url);
        let mut pending_set = ResumeStore::load(path.clone());
        pending_set.begin_session(a);
        assert!(pending_set.record_for_session(a, 46.0, 75.0));
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(pending_set.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        let mut pending_delete = ResumeStore::load(path.clone());
        pending_delete.begin_session(a);
        assert!(pending_delete.record_for_session(a, 74.9, 75.0));
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(pending_delete.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear_all();
        clearing.save().unwrap();
        // Loading B is a new session for B only; the pre-clear sessions of A
        // and the URL remain invalid, including their deferred writes.
        old.begin_session(b);
        assert!(old.progress_allowed(b), "fresh B is allowed after clear all");
        assert!(!old.progress_allowed(a), "old A is still blocked after loading B");
        assert!(!old.progress_allowed(url), "old URL is still blocked after loading B");
        assert!(!old.record_for_session(a, 44.0, 75.0));
        assert!(!old.record_for_session(url, 24.0, 75.0));
        assert!(old.record_for_session(b, 21.0, 75.0));
        old.save().unwrap();
        pending_set.begin_session(b);
        pending_set.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), None, "old pending A is not restored");
        assert_eq!(disk.point_for(url), None);
        assert_eq!(disk.point_for(b), Some(21.0));

        // A genuine replay of A and of the URL can save again, and a stale
        // pre-clear deferred delete cannot erase that replay when retried.
        old.begin_session(a);
        assert!(old.progress_allowed(a));
        assert!(old.record_for_session(a, 27.0, 75.0));
        old.begin_session(url);
        assert!(old.progress_allowed(url));
        assert!(old.record_for_session(url, 26.0, 75.0));
        old.save().unwrap();
        pending_delete.begin_session(b);
        pending_delete.save().unwrap();
        let restarted = ResumeStore::load(path.clone());
        assert_eq!(restarted.point_for(a), Some(27.0));
        assert_eq!(restarted.point_for(url), Some(26.0));
        assert_eq!(restarted.point_for(b), Some(21.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_eviction_blocks_deferred_writes_and_deletes_but_keeps_unrelated_progress() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-evict-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.record(b, 30.0, 75.0);
            seed.save().unwrap();
        }
        let mut stale_set = ResumeStore::load(path.clone());
        stale_set.begin_session(a);
        assert!(stale_set.record_for_session(a, 46.0, 75.0));
        let mut stale_delete = ResumeStore::load(path.clone());
        stale_delete.begin_session(a);
        assert!(stale_delete.record_for_session(a, 74.9, 75.0));
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(stale_delete.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        let mut unrelated = ResumeStore::load(path.clone());
        unrelated.begin_session(b);

        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(a);
        clearing.save().unwrap();
        for index in 0..1200 {
            clearing.clear(&format!(r"C:\x\items\Gone {index}.mkv"));
        }
        clearing.save().unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(raw["cleared"].as_object().unwrap().len() <= 500);
        let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
        assert!(!text.contains("gone 0") && !text.contains("items\\"));

        stale_set.save().unwrap();
        let mut replay = ResumeStore::load(path.clone());
        replay.begin_session(a);
        assert!(replay.record_for_session(a, 27.0, 75.0));
        replay.save().unwrap();
        stale_delete.save().unwrap();
        assert!(unrelated.record_for_session(b, 31.0, 75.0));
        unrelated.save().unwrap();

        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(27.0), "stale set/delete did not win");
        assert_eq!(disk.point_for(b), Some(31.0), "unrelated active session saves");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_active_unrelated_session_without_a_saved_entry_survives_eviction() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-active-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut active_b = ResumeStore::load(path.clone());
        active_b.begin_session(b);
        let mut stale_a = ResumeStore::load(path.clone());
        stale_a.begin_session(a);
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(a);
        for index in 0..1200 {
            clearing.clear(&format!(r"C:\x\batch\Gone {index}.mkv"));
        }
        clearing.save().unwrap();
        assert!(!stale_a.record_for_session(a, 45.5, 75.0));
        stale_a.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), None);
        assert!(active_b.record_for_session(b, 32.0, 75.0));
        active_b.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(b), Some(32.0), "unrelated active B still saves");
        let mut replay = ResumeStore::load(path.clone());
        replay.begin_session(a);
        assert!(replay.record_for_session(a, 27.0, 75.0));
        replay.save().unwrap();
        let cold = ResumeStore::load(path.clone());
        assert_eq!(cold.point_for(a), Some(27.0));
        assert_eq!(cold.point_for(b), Some(32.0));
        let raw = std::fs::read_to_string(&path).unwrap().to_lowercase();
        assert!(!raw.contains("gone 0") && !raw.contains("batch\\"));
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(parsed["cleared"].as_object().unwrap().len() <= 500);
        assert!(parsed["active"].as_object().unwrap().len() <= 500);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_turnover_cleans_active_ownership_and_eviction_keeps_live_sessions() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-turnover-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut win_a = ResumeStore::load(path.clone());
        win_a.begin_session(a);
        let mut win_b = ResumeStore::load(path.clone());
        win_b.begin_session(b);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let mut churn = ResumeStore::load(path.clone());
        for index in 0..500 {
            churn.begin_session(&format!(r"C:\x\clips\Clip{index:03}.mkv"));
        }
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            raw["active"].as_object().unwrap().len() <= 3,
            "source turnover must release old active tokens"
        );
        // Clear A and evict its marker with a batch over the bound.
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(a);
        for index in 0..500 {
            clearing.clear(&format!(r"C:\x\items\Gone {index}.mkv"));
        }
        clearing.save().unwrap();
        // Fresh replay of A registers a new live owner; the old paused window
        // must not piggyback on that token.
        let mut replay = ResumeStore::load(path.clone());
        replay.begin_session(a);
        assert!(replay.record_for_session(a, 27.0, 75.0));
        replay.save().unwrap();
        assert!(
            !win_a.record_for_session(a, 45.083, 75.0),
            "old paused A must not overwrite fresh replay"
        );
        win_a.save().unwrap();
        // B was never cleared and has no fallback entry, but its live owner
        // must still be able to save even after the bounded eviction.
        assert!(
            win_b.record_for_session(b, 31.0, 75.0),
            "unrelated live B must keep saving after eviction"
        );
        win_b.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(27.0));
        assert_eq!(disk.point_for(b), Some(31.0));
        let raw = std::fs::read_to_string(&path).unwrap().to_lowercase();
        assert!(!raw.contains("clip000") && !raw.contains("gone 0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_originating_session_can_restart_or_complete_cleanup() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-origin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.record(b, 30.0, 75.0);
            seed.save().unwrap();
        }
        let mut old_a = ResumeStore::load(path.clone());
        old_a.begin_session_for(a, Some(10));
        let mut old_b = ResumeStore::load(path.clone());
        old_b.begin_session_for(b, Some(20));
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(a);
        clearing.clear(b);
        clearing.save().unwrap();
        // Automatic or unbound near-zero writes cannot release suppression.
        assert!(!old_a.record_for_session(a, 1.5, 75.0));
        assert!(!old_a.restart_session(a, None));
        assert!(!old_a.restart_session(a, Some(999)));
        assert!(!old_a.progress_allowed(a));
        old_a.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), None);
        // A fresh replay updates A; the old window finishing A cannot delete it.
        let mut fresh = ResumeStore::load(path.clone());
        fresh.begin_session_for(a, Some(11));
        assert!(fresh.record_for_session(a, 27.0, 75.0));
        fresh.save().unwrap();
        assert!(old_a.progress_allowed(a) == false);
        assert!(!old_a.complete_session(a, Some(10)), "stale completion must not clear replay");
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(27.0));
        // The current originating session completes normally.
        assert!(fresh.complete_session(a, Some(11)));
        fresh.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), None);
        // Genuine explicit Start over from the originating session releases
        // suppression and allows later progress to save.
        assert!(old_b.restart_session(b, Some(20)));
        assert!(old_b.progress_allowed_for(b, Some(20)));
        assert!(old_b.record_for_session(b, 21.0, 75.0));
        old_b.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(b), Some(21.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_windows_on_one_source_release_only_their_own_claim() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-concurrent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut first = ResumeStore::load(path.clone());
        first.begin_session(a);
        let mut second = ResumeStore::load(path.clone());
        second.begin_session(a);
        // Second window seeks to zero/saves, then exits.
        assert!(second.record_for_session(a, 0.0, 75.0));
        second.save().unwrap();
        second.end_session();
        // First window also seeks to zero/saves; it survives.
        assert!(first.record_for_session(a, 0.0, 75.0));
        first.save().unwrap();
        let mut clearing = ResumeStore::load(path.clone());
        for index in 0..501 {
            clearing.clear(&format!(r"C:\x\items\Gone {index}.mkv"));
        }
        clearing.save().unwrap();
        assert!(first.record_for_session(a, 31.0, 75.0));
        first.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(31.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_clear_retry_cannot_clear_a_newer_replay() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedclear-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.clear(a);
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(old.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(a);
        clearing.save().unwrap();
        let mut replay = ResumeStore::load(path.clone());
        replay.begin_session_for(a, Some(2));
        assert!(replay.record_for_session(a, 27.0, 75.0));
        replay.save().unwrap();
        old.begin_session_for(b, Some(1));
        assert!(old.record_for_session(b, 19.0, 75.0));
        old.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(27.0), "failed old clear must not erase newer replay");
        assert_eq!(disk.point_for(b), Some(19.0));
        let mut newer = ResumeStore::load(path.clone());
        newer.begin_session_for(a, Some(3));
        assert!(newer.record_for_session(a, 33.0, 75.0));
        newer.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(33.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_clear_all_retry_recovers_and_preserves_newer_progress() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedall-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.clear_all();
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(old.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        old.begin_session_for(b, Some(2));
        assert!(old.record_for_session(b, 19.0, 75.0));
        old.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), None, "old fallback is cleared on recovery");
        assert_eq!(disk.point_for(b), Some(19.0), "next video saves after recovery");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_superseded_failed_clear_all_retry_preserves_newer_progress_and_saves_new() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedall-superseded-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.clear_all();
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(old.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        let mut clearing = ResumeStore::load(path.clone());
        clearing.clear(a);
        clearing.save().unwrap();
        let mut replay = ResumeStore::load(path.clone());
        replay.begin_session_for(a, Some(2));
        assert!(replay.record_for_session(a, 27.0, 75.0));
        replay.save().unwrap();
        old.begin_session_for(b, Some(1));
        assert!(old.record_for_session(b, 19.0, 75.0));
        old.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(27.0), "newer replay survives the stale burst retry");
        assert_eq!(disk.point_for(b), Some(19.0), "the next video saves after the burst is discarded");
        let mut newer = ResumeStore::load(path.clone());
        newer.begin_session_for(a, Some(3));
        assert!(newer.record_for_session(a, 33.0, 75.0));
        newer.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(33.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_active_owner_migrates_into_concurrent_owners() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-owner-migrate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let token = token_for(&key_for(r"C:\x\a.mkv"));
        std::fs::write(
            &path,
            format!(r#"{{"active":{{"{token}":10}},"active_owner":{{"{token}":7}}}}"#),
        )
        .unwrap();
        let _store = ResumeStore::load(path.clone());
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["active_owners"][&token], serde_json::json!([7]));
        assert_eq!(raw["active_owner"][&token], serde_json::json!(7));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_selective_clear_does_not_block_a_fresh_replay_in_the_same_session() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedselective-replay-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut store = ResumeStore::load(path.clone());
        store.begin_session_for(a, Some(1));
        assert!(store.complete_session(a, Some(1)));
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(store.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        // Explicit Replay in the same page session must own the post-clear sequence.
        assert!(store.restart_session(a, Some(1)));
        assert!(store.record_for_session(a, 7.0, 75.0));
        store.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(7.0));
        assert!(store.record_for_session(a, 23.0, 75.0));
        store.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(23.0));
        assert!(store.record_for_session(a, 27.0, 75.0));
        store.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(27.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_selective_clear_does_not_block_reopening_the_same_source() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedselective-reopen-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut window = ResumeStore::load(path.clone());
        window.begin_session_for(a, Some(10));
        assert!(window.clear(a));
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(window.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        // Next -> Previous reopens A with a fresh page session while the old
        // selective clear is still pending.
        window.begin_session_for(b, Some(11));
        assert!(!window.record_for_session(b, 0.5, 75.0));
        window.begin_session_for(a, Some(12));
        assert!(window.record_for_session(a, 7.0, 75.0));
        window.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), Some(7.0));
        assert_eq!(disk.point_for(b), None);
        assert!(!window.progress_allowed_for(a, Some(10)), "old page session stays rejected");
        assert!(window.record_for_session(a, 27.0, 75.0));
        window.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(27.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_superseded_failed_clear_all_retry_reconciles_untouched_and_changed_entries() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedall-reconcile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        let c = r"C:\x\c.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.record(c, 13.0, 75.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.begin_session_for(a, Some(1));
        old.clear_all();
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(old.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        // An unrelated peer writes newer progress for C after the failed Clear all.
        let mut peer = ResumeStore::load(path.clone());
        peer.begin_session_for(c, Some(20));
        assert!(peer.record_for_session(c, 26.0, 75.0));
        peer.save().unwrap();
        old.begin_session_for(b, Some(2));
        assert!(old.record_for_session(b, 19.0, 75.0));
        old.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), None, "untouched A is still cleared");
        assert_eq!(disk.point_for(c), Some(26.0), "newer peer C progress survives");
        assert_eq!(disk.point_for(b), Some(19.0), "the next video saves");
        assert!(!disk.progress_allowed(a), "an old A session cannot recreate the cleared row");
        let mut fresh = ResumeStore::load(path.clone());
        fresh.begin_session_for(a, Some(3));
        assert!(fresh.record_for_session(a, 33.0, 75.0));
        fresh.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(33.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_superseded_failed_clear_all_retry_preserves_peer_removal() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedall-removed-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        let c = r"C:\x\c.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.record(c, 13.0, 75.0);
            seed.save().unwrap();
        }
        let mut old = ResumeStore::load(path.clone());
        old.begin_session_for(a, Some(1));
        old.clear_all();
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(old.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        // An unrelated peer removes C after the failed Clear all.
        let mut peer = ResumeStore::load(path.clone());
        peer.clear(c);
        peer.save().unwrap();
        old.begin_session_for(b, Some(2));
        assert!(old.record_for_session(b, 19.0, 75.0));
        old.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), None, "untouched A is still cleared");
        assert_eq!(disk.point_for(c), None, "the peer removal survives");
        assert_eq!(disk.point_for(b), Some(19.0));
        let raw = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(
            parsed["cleared"].as_object().unwrap().contains_key(&token_for(&key_for(c))),
            "the peer's removal marker is retained"
        );
        assert!(!disk.progress_allowed(c), "an old C session cannot recreate the removed row");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_selective_clear_cannot_reuse_its_projected_generation_for_a_peer_removal() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-failedclear-race-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut window1 = ResumeStore::load(path.clone());
        window1.begin_session_for(a, Some(1));
        assert!(window1.clear(a));
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(window1.save().is_err());
        std::fs::remove_dir(&tmp).unwrap();
        // The failed A clear leaves a projected generation. B is opened near
        // the end, so its fallback save is skipped and nothing is committed yet.
        window1.begin_session_for(b, Some(2));
        assert!(!window1.record_for_session(b, 68.0, 75.0));
        // A peer deletes B in the meantime; its marker must outrank the older
        // B session's projected generation.
        let mut peer = ResumeStore::load(path.clone());
        assert!(peer.clear(b));
        peer.save().unwrap();
        assert!(
            !window1.progress_allowed_for(b, Some(2)),
            "the pre-deletion B session must not write after the peer removal"
        );
        assert!(!window1.record_for_session(b, 68.0, 75.0));
        window1.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(b), None);
        assert_eq!(disk.point_for(a), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn held_failed_selective_clear_still_recovers_same_window_replay() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-held-replay-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("resume.json");
        let a = r"C:\x\a.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut w = ResumeStore::load(path.clone());
        w.begin_session_for(a, Some(1));
        assert!(w.clear(a));
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(w.save().is_err());
        w.begin_session_for(a, Some(2));
        std::fs::remove_dir(&tmp).unwrap();
        assert!(w.record_for_session(a, 7.0, 75.0));
        w.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(7.0));
        let mut peer = ResumeStore::load(path.clone());
        assert!(peer.clear(a));
        peer.save().unwrap();
        assert!(!w.progress_allowed_for(a, Some(2)));
        let mut fresh = ResumeStore::load(path.clone());
        fresh.begin_session_for(a, Some(3));
        assert!(fresh.record_for_session(a, 33.0, 75.0));
        fresh.save().unwrap();
        assert_eq!(ResumeStore::load(path.clone()).point_for(a), Some(33.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn held_failed_clear_all_still_recovers_same_window_save() {
        let dir = std::env::temp_dir().join(format!(
            "goose-resume-held-clearall-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("resume.json");
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        {
            let mut seed = ResumeStore::load(path.clone());
            seed.record(a, 45.0, 75.0);
            seed.save().unwrap();
        }
        let mut w = ResumeStore::load(path.clone());
        w.begin_session_for(a, Some(1));
        w.clear_all();
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(w.save().is_err());
        w.begin_session_for(b, Some(2));
        std::fs::remove_dir(&tmp).unwrap();
        assert!(w.progress_allowed_for(b, Some(2)));
        assert!(w.record_for_session(b, 19.0, 75.0));
        w.save().unwrap();
        let disk = ResumeStore::load(path.clone());
        assert_eq!(disk.point_for(a), None);
        assert_eq!(disk.point_for(b), Some(19.0));
        let mut peer = ResumeStore::load(path.clone());
        peer.clear_all();
        peer.save().unwrap();
        assert!(!w.progress_allowed_for(b, Some(2)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn review_peer(first_all: bool, peer_all: bool, held: bool) {
        let dir = std::env::temp_dir().join(format!(
            "gp-review9-{}-{}-{}-{}",
            std::process::id(),
            first_all,
            peer_all,
            held
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("resume.json");
        let a = r"C:\x\a.mkv";
        let b = r"C:\x\b.mkv";
        let mut w = ResumeStore::load(path.clone());
        w.record(a, 45., 75.);
        w.save().unwrap();
        let mut peer = ResumeStore::load(path.clone());
        w.begin_session_for(a, Some(1));
        if first_all {
            w.clear_all();
        } else {
            assert!(w.clear(a));
        }
        let tmp = path.with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(w.save().is_err());
        if !held {
            std::fs::remove_dir(&tmp).unwrap();
        }
        w.begin_session_for(b, Some(2));
        if held {
            std::fs::remove_dir(&tmp).unwrap();
        }
        assert!(w.progress_allowed_for(b, Some(2)));
        assert!(!w.record_for_session(b, 68., 75.));
        let stamp = w.session_stamp(&key_for(b));
        if peer_all {
            peer.clear_all();
        } else {
            assert!(peer.clear(b));
        }
        peer.save().unwrap();
        let d = peer.disk_or_fallback();
        assert!(
            !w.progress_allowed_for(b, Some(2)),
            "stale: started {} profile {} peer seq {} epoch {}",
            stamp.started_sequence,
            stamp.profile_epoch,
            d.sequence,
            d.epoch
        );
        w.begin_session_for(b, Some(3));
        assert!(w.record_for_session(b, 21., 75.));
        w.save().unwrap();
        assert_eq!(peer.point_for(b), Some(21.));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn review_peer_selective() {
        review_peer(false, false, false);
    }

    #[test]
    fn review_peer_selective_all() {
        review_peer(false, true, false);
    }

    #[test]
    fn review_peer_held() {
        review_peer(false, false, true);
    }

    #[test]
    fn review_peer_held_all() {
        review_peer(false, true, true);
    }

    #[test]
    fn review_peer_all_selective() {
        review_peer(true, false, false);
    }

    #[test]
    fn review_peer_all_all() {
        review_peer(true, true, false);
    }

    #[test]
    fn review_peer_boundary() {
        assert!(!is_finished(59.999, 75.));
        assert!(is_finished(60., 75.));
        assert!(is_finished(68., 75.));
    }

    #[test]
    fn pruning_keeps_the_newest_entries() {
        let dir = std::env::temp_dir().join(format!("goose-resume-prune-{}", std::process::id()));
        let path = dir.join("resume.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = ResumeStore::load(path);
        for i in 0..(MAX_ENTRIES + 20) {
            let key = format!("file{i}");
            store.file.entries.insert(
                key,
                ResumeEntry { position: 10.0, duration: 100.0, updated: i as u64 },
            );
        }
        store.prune();
        assert_eq!(store.entries().len(), MAX_ENTRIES);
        assert!(store.entries().contains_key(&format!("file{}", MAX_ENTRIES + 19)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    mod independent_queue {
        use super::*;

        fn check(all: bool, switch: bool, peer_delete: bool) {
            let tmpdir = std::env::temp_dir().join(format!(
                "gp-held-independent-{}-{}-{}-{}-{}",
                std::process::id(),
                all,
                switch,
                peer_delete,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&tmpdir).unwrap();
            let path = tmpdir.join("resume.json");
            let tmp = path.with_extension("tmp");
            let a = r"C:\x\a.mkv";
            let target = if all { r"C:\x\b.mkv" } else { a };
            let mut w = ResumeStore::load(path.clone());
            w.begin_session_for(a, Some(1));
            assert!(w.record_for_session(a, 45., 75.));
            w.save().unwrap();
            std::fs::create_dir(&tmp).unwrap();
            if all {
                w.clear_all();
            } else {
                assert!(w.clear(a));
            }
            assert!(w.save().is_err());
            w.begin_session_for(target, Some(2));
            assert!(w.record_for_session(target, 19., 75.), "record rejected");
            assert!(w.save().is_err());
            std::fs::remove_dir(&tmp).unwrap();
            if peer_delete {
                let mut peer = ResumeStore::load(path.clone());
                peer.clear(target);
                peer.save().unwrap();
            }
            if switch {
                w.begin_session_for(r"C:\x\c.mkv", Some(3));
            }
            w.save().unwrap();
            let disk = ResumeStore::load(path.clone());
            assert_eq!(
                disk.point_for(target),
                if peer_delete { None } else { Some(19.) },
                "retry lost queued position or restored deleted progress: {:?}",
                path
            );
            if all {
                assert_eq!(disk.point_for(a), None);
            }
            let _ = std::fs::remove_dir_all(&tmpdir);
        }

        #[test]
        fn selective_retry() {
            check(false, false, false);
        }

        #[test]
        fn all_retry() {
            check(true, false, false);
        }

        #[test]
        fn selective_switch() {
            check(false, true, false);
        }

        #[test]
        fn all_switch() {
            check(true, true, false);
        }

        #[test]
        fn peer_selective() {
            check(false, false, true);
        }

        #[test]
        fn peer_all() {
            check(true, false, true);
        }
    }
}
