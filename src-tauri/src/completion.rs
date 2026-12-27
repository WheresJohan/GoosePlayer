//! Main engine only. All reads occur inside the load-order lock. The wrapper
//! crashes on node reads, so reject unstable or incomplete scalar snapshots.
use crate::load_order::{LoadOrder, LOADS};
use serde_json::Value;

use tauri::AppHandle;
use tauri_plugin_libmpv::MpvExt;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Owner {
    token: u64,
    session: u64,
    attempt: u64,
    entry: i64,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "snake_case", untagged)]
pub enum Outcome {
    Committed(Owner),
    Status(Status),
}
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status { Skipped, Unbound }

pub fn publish(token: u64, owner: Option<Owner>) -> Outcome {
    if !LOADS.current(token) { return Outcome::Status(Status::Skipped); }
    owner.map_or(Outcome::Status(Status::Unbound), Outcome::Committed)
}

// Lock order: committed load, then gate. Reservations and intent changes
// take only the gate, so both can win during the slow scalar reads.
pub(crate) struct Gate {
    active: Option<Owner>,
    intent: u64,
    attempt: u64,
    generation: u64,
    suspended: bool,
    armed: bool,
    consumed: bool,
}

impl Gate {
    pub(crate) const fn new() -> Self {
        Self { active: None, intent: 0, attempt: 0, generation: 0, suspended: true, armed: false, consumed: false }
    }

    fn change(&mut self, intent: u64, attempt: u64, generation: u64) -> bool {
        // Out-of-order messages cannot restore an older authorization.
        // Require a strictly newer valid intent after any ambiguous update.
        self.suspended = true;
        if intent <= self.intent || generation > intent { return false; }
        self.intent = intent;
        // Planning is temporary: preserve the consumed bit across failure.
        if attempt == 0 { return true; }
        if attempt < self.attempt || (attempt == self.attempt && generation < self.generation) {
            return false;
        }
        if self.attempt != attempt || self.generation != generation {
            self.armed = generation == 0;
            self.consumed = false;
        }
        self.attempt = attempt;
        self.generation = generation;
        self.suspended = false;
        true
    }

    fn matches(&self, owner: Owner, intent: u64, generation: u64) -> bool {
        !self.suspended && self.active == Some(owner) && self.attempt == owner.attempt && self.intent == intent
            && self.generation == generation && self.attempt != 0
    }
}

#[tauri::command]
pub fn playback_intent(intent: u64, attempt: u64, generation: u64) -> bool {
    LOADS.gate.lock().is_ok_and(|mut g| g.change(intent, attempt, generation))
}

type Read<'a> = dyn Fn(&str, &str) -> Option<Value> + 'a;
fn reader(app: &AppHandle) -> impl Fn(&str, &str) -> Option<Value> + '_ {
    move |name, format| app.mpv().get_property(name.into(), format.into(), "main").ok()
}

fn entry(read: &Read, playing: bool) -> Option<i64> {
    let id = || read("playlist/0/id", "int64")?.as_i64();
    let first = id()?;
    if !(1..=9_007_199_254_740_991).contains(&first)
        || read("playlist/count", "int64")?.as_i64()? != 1
        || !read("playlist/0/current", "flag")?.as_bool()?
        || (playing && !read("playlist/0/playing", "flag")?.as_bool()?)
        || read("playlist/0/playlist-path", "string").is_some_and(|v| !v.is_null())
        || id()? != first { return None; }
    Some(first)
}

pub fn capture(app: &AppHandle, token: u64, session: Option<u64>, attempt: u64, name: Option<&str>) -> Option<Owner> {
    let read = reader(app);
    let id = entry(&read, false)?;
    if read("playlist/0/filename", "string")?.as_str()? != name?
        || entry(&read, false)? != id || !LOADS.current(token) { return None; }
    let owner = Owner { token, attempt, session: session?, entry: id };
    LOADS.gate.lock().ok()?.active = Some(owner);
    Some(owner)
}

fn state(read: &Read, expected: i64) -> Option<bool> {
    if entry(read, true)? != expected || read("seeking", "flag")?.as_bool()? { return None; }
    let eof = read("eof-reached", "flag")?.as_bool()?;
    if entry(read, true)? != expected || read("seeking", "flag")?.as_bool()?
        || read("eof-reached", "flag")?.as_bool()? != eof || entry(read, true)? != expected { return None; }
    Some(eof)
}

fn probe(order: &LoadOrder, owner: Owner, intent: u64, generation: u64, read: &Read) -> Option<bool> {
    order.inspect(owner.token, || {
        let eof = state(read, owner.entry)?;
        let mut gate = order.gate.lock().ok()?;
        if !gate.matches(owner, intent, generation) { return None; }
        if !eof { gate.armed = true; }
        Some(eof)
    })
}

#[tauri::command]
pub async fn playback_state(app: AppHandle, owner: Owner, intent: u64, generation: u64) -> Option<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        probe(&LOADS, owner, intent, generation, &reader(&app))
    }).await.ok().flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action { Close, Shutdown }

fn dispatch(order: &LoadOrder, owner: Owner, intent: u64, generation: u64, action: Action,
            read: &Read, confirm: impl FnOnce() -> bool,
            effect: impl FnOnce(Action) -> Result<(), String>) -> Result<bool, String> {
    // Claim one decision per end, including a declined or dismissed dialog.
    // Release both locks while asking, then check the live entry and intent
    // again. A new file, seek or setting change invalidates the answer.
    let authorize = |claimed: bool| order.with_active(owner.token, || {
        if state(read, owner.entry) != Some(true) { return false; }
        let Ok(mut gate) = order.gate.lock() else { return false; };
        if !order.current(owner.token) || !gate.matches(owner, intent, generation)
            || !gate.armed || gate.consumed != claimed { return false; }
        gate.consumed = true;
        true
    });
    if !authorize(false) { return Ok(false); }
    if action == Action::Shutdown && (!confirm() || !authorize(true)) {
        return Ok(false);
    }
    effect(action)?; // No load or gate locks across callbacks.
    Ok(true)
}

#[tauri::command]
pub async fn completion_action(app: AppHandle, owner: Owner, intent: u64, generation: u64,
                               action: Action) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        dispatch(&LOADS, owner, intent, generation, action, &reader(&app), || crate::sleep::confirm_shutdown(&app), |action| {
            #[cfg(test)]
            { let _ = action; panic!("tests must inject a recording effect"); }
            #[cfg(not(test))]
            match action {
                Action::Close => { crate::quit_app(app.clone()); Ok(()) }
                Action::Shutdown => crate::shutdown_pc(30),
            }
        })
    }).await.map_err(|_| "Could not verify completion".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn prop(key: &str, _: &str) -> Option<Value> {
        Some(match key {
            "playlist/0/id" => json!(7), "playlist/count" => json!(1),
            "playlist/0/current" | "playlist/0/playing" | "eof-reached" => json!(true),
            "seeking" => json!(false), _ => return None,
        })
    }
    #[test]
    fn requires_stable_sole_current_playing_entry() {
        assert_eq!(state(&prop, 7), Some(true));
        assert_eq!(state(&prop, 8), None);
        for (key, value) in [("playlist/0/current", json!(false)), ("playlist/0/playing", json!(false)),
            ("playlist/count", json!(2)), ("playlist/0/playlist-path", json!("expanded")),
            ("seeking", json!(true)), ("eof-reached", Value::Null)] {
            assert_eq!(state(&|k, f| if k == key { Some(value.clone()) } else { prop(k, f) }, 7), None);
        }
    }
    #[test]
    fn distinguishes_results_and_attempts() {
        let a = Owner { token: 2, session: 4, attempt: 5, entry: 7 };
        assert_ne!(a, Owner { attempt: 6, ..a });
        assert_eq!(json!(Outcome::Committed(a))["attempt"], 5);
        assert_eq!(json!(Outcome::Status(Status::Skipped)), "skipped");
        assert_eq!(json!(Outcome::Status(Status::Unbound)), "unbound");
    }
    #[test]
    fn rejects_transition_between_samples() {
        let seen = std::cell::Cell::new(false);
        assert_eq!(state(&|k, f| {
            if k == "eof-reached" { seen.set(true); }
            if k == "playlist/0/id" && seen.get() { Some(json!(3)) } else { prop(k, f) }
        }, 7), None);
    }

    fn fixture() -> (LoadOrder, Owner) {
        let order = LoadOrder::new();
        let owner = Owner { token: order.note(), session: 1, attempt: 2, entry: 7 };
        order.commit(owner.token, || {
            let mut gate = order.gate.lock().unwrap();
            gate.active = Some(owner);
            assert!(gate.change(3, 2, 0));
        });
        (order, owner)
    }

    #[test]
    fn genuine_once_per_generation_and_callbacks_can_reserve() {
        for action in [Action::Close, Action::Shutdown] {
            let (order, owner) = fixture();
            let mut effects = Vec::new();
            let mut record = |a| { effects.push(a); Ok(()) };
            assert!(dispatch(&order, owner, 3, 0, action, &prop, || action == Action::Shutdown, &mut record).unwrap());
            assert!(!dispatch(&order, owner, 3, 0, action, &prop, || action == Action::Shutdown, &mut record).unwrap());
            assert!(order.gate.lock().unwrap().change(4, 2, 4));
            assert!(!dispatch(&order, owner, 4, 4, action, &prop, || action == Action::Shutdown, &mut record).unwrap());
            assert_eq!(probe(&order, owner, 4, 4, &|k,f| {
                if k == "eof-reached" { Some(json!(false)) } else { prop(k,f) }
            }), Some(false));
            assert!(dispatch(&order, owner, 4, 4, action, &prop, || true, |a| {
                order.commit(order.note(), || ());
                record(a)
            }).unwrap());
            assert_eq!(effects, [action, action]);
        }
    }

    #[test]
    fn shutdown_decline_consumes_the_prompt_and_cannot_be_retried() {
        let (order, owner) = fixture();
        assert!(!dispatch(&order, owner, 3, 0, Action::Shutdown, &prop, || false, |_| panic!()).unwrap());
        assert!(!dispatch(&order, owner, 3, 0, Action::Shutdown, &prop, || panic!(), |_| panic!()).unwrap());
    }

    #[test]
    fn shutdown_rechecks_load_intent_and_eof_after_confirmation() {
        for change in ["load", "intent", "eof"] {
            let (order, owner) = fixture();
            let eof = std::cell::Cell::new(true);
            let read = |k: &str, f: &str| if k == "eof-reached" { Some(json!(eof.get())) } else { prop(k, f) };
            assert!(!dispatch(&order, owner, 3, 0, Action::Shutdown, &read, || {
                match change {
                    "load" => { order.commit(order.note(), || ()); }
                    "intent" => assert!(order.gate.lock().unwrap().change(4, 2, 0)),
                    _ => eof.set(false),
                }
                true
            }, |_| panic!()).unwrap());
        }
    }

    #[test]
    fn competing_reservation_home_quality_and_seek_win_during_sample() {
        for switch in [None, Some((0,0)), Some((3,0)), Some((2,4))] {
            let (order, owner) = fixture();
            let once = std::sync::Once::new();
            let read = |k: &str, f: &str| {
                if k == "eof-reached" {
                    once.call_once(|| std::thread::scope(|scope| {
                        scope.spawn(|| match switch {
                            None => { order.note(); }
                            Some((attempt, generation)) => {
                                assert!(order.gate.lock().unwrap().change(4, attempt, generation));
                            }
                        });
                    }));
                }
                prop(k,f)
            };
            assert!(!dispatch(&order, owner, 3, 0, Action::Close, &read, || panic!(), |_| panic!()).unwrap());
        }
    }

    #[test]
    fn ambiguous_or_wrong_identity_never_dispatches() {
        let (order, owner) = fixture();
        for wrong in [Owner { session: 2, ..owner }, Owner { attempt: 8, ..owner },
                      Owner { entry: 9, ..owner }, Owner { token: 2, ..owner }] {
            assert!(!dispatch(&order, wrong, 3, 0, Action::Shutdown, &prop, || panic!(), |_| panic!()).unwrap());
        }
        for key in ["playlist/0/current", "playlist/0/id", "playlist/0/playing", "eof-reached", "seeking"] {
            assert!(!dispatch(&order, owner, 3, 0, Action::Shutdown,
                &|k,f| if k == key { None } else { prop(k,f) }, || panic!(), |_| panic!()).unwrap());
        }
    }

    #[test]
    fn planning_cannot_reset_consumed_or_revive_a_stale_counter() {
        let (order, owner) = fixture();
        assert!(dispatch(&order, owner, 3, 0, Action::Close, &prop, || panic!(), |_| Ok(())).unwrap());
        let mut gate = order.gate.lock().unwrap();
        assert!(gate.change(4, 0, 0));
        assert!(gate.change(5, 2, 0));
        assert!(gate.consumed);
        assert!(!gate.change(4, 2, 0));
        assert!(!gate.matches(owner, 5, 0));
    }

    #[test]
    fn setting_change_invalidates_pending_decision() {
        let (order, owner) = fixture();
        let once = std::sync::Once::new();
        let read = |k: &str, f: &str| {
            if k == "eof-reached" {
                once.call_once(|| assert!(order.gate.lock().unwrap().change(4, 2, 0)));
            }
            prop(k, f)
        };
        assert!(!dispatch(&order, owner, 3, 0, Action::Shutdown, &read, || panic!(), |_| panic!()).unwrap());
    }
}
