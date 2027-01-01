use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::keys::{default_keymap, validate_keymap, KeyBinding};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Share {
    pub name: String,
    /// `\\server\share` (the root of a Windows shared folder).
    pub path: String,
}

impl Default for Share {
    fn default() -> Self {
        Self {
            name: String::new(),
            path: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaServer {
    pub name: String,
    /// The address of the server's UPnP description file.
    pub description: String,
}

impl Default for MediaServer {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
        }
    }
}

/// The disk a library folder was on when it was tracked (see `volume::id`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceVolume {
    pub path: String,
    pub volume: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleStyle {
    pub font_family: String,
    pub font_size: f64,
    pub color: String,
    pub border_size: f64,
    pub border_color: String,
    pub shadow_offset: f64,
    pub position: f64,
    pub ass_override: bool,
    pub bold: bool,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font_family: "Segoe UI".into(),
            font_size: 52.0,
            color: "#FFFFFF".into(),
            border_size: 2.5,
            border_color: "#000000".into(),
            shadow_offset: 0.5,
            position: 95.0,
            ass_override: false,
            bold: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: u32,
    pub theme: String,
    pub accent: String,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub resume_enabled: bool,
    pub autoplay_next: bool,
    pub invert_timeline_wheel: bool,
    pub progress_line: bool,
    pub always_on_top: String,
    pub borderless: bool,
    pub repeat: String,
    pub screenshot_dir: String,
    pub screenshot_include_subs: bool,
    /// "minimal" | "classic" (the look of 0.8.1 and older).
    pub dock_theme: String,
    pub dock_position: String,
    pub dock_opacity: f64,
    pub dock_size: f64,
    pub thumbnail_size: f64,
    pub open_in_new_window: bool,
    /// H6: `gooseplayer://` links are handled only when the link type is on.
    /// The owner's Settings switch writes this beside the registry key.
    pub link_type_enabled: bool,
    pub after_playback: String,
    /// A6: "off" | "soft" | "medium" | "strong". The engine draws a blurred
    /// border around the picture in the picture's own colours.
    pub ambient_glow: String,
    /// F5: mpv chooses the tracks from these fixed lists. Off keeps Phase 3's
    /// behaviour exactly (no option is set).
    pub use_language_rules: bool,
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    /// "none" | "forced" | "any" -> subs-with-matching-audio no|forced|yes.
    pub subs_with_matching_audio: String,
    /// "none" | "default" -> subs-fallback no|default.
    pub subs_when_no_match: String,
    /// C5.3: skip intro, recap and credits chapters as playback runs into
    /// them. All three are off by default.
    pub skip_intro: bool,
    pub skip_recap: bool,
    pub skip_credits: bool,
    /// D3: "off" | "sharpen" | "fsr" | "anime4k". The page sends the name;
    /// Rust owns the shader files and the mpv option.
    pub upscale_preset: String,
    pub subtitle_style: SubtitleStyle,
    pub keymap: Vec<KeyBinding>,
    /// G3.6 / J2.1: the shared folders the owner added. A name and a path
    /// only; the app never keeps a user name or a password for a share.
    pub shares: Vec<Share>,
    /// J2.5: the DLNA media servers the owner picked, by the address of the
    /// server's own description file.
    pub media_servers: Vec<MediaServer>,
    /// G4.1: the folders the video library scans.
    pub library_sources: Vec<String>,
    /// 0.8.2: the disks of those folders. A folder without an entry comes from
    /// an older version, or its disk has no lasting identity.
    pub library_volumes: Vec<SourceVolume>,
    /// G4.1 (default true): scan when the Library opens and a source changed.
    pub library_scan_on_open: bool,
    /// G4.1: the last stamp of each source folder (`<mtime_ms>|<path>`), so an
    /// open can tell whether anything moved.
    pub library_scan_stamps: Vec<String>,
    /// H7.3 (default off): one update check per day at most, at a start.
    pub check_updates_at_start: bool,
    /// H7.3: when the last automatic check ran, in milliseconds since 1970.
    pub last_update_check: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            theme: "system".into(),
            accent: "#f5b45c".into(),
            volume: 100.0,
            muted: false,
            speed: 1.0,
            resume_enabled: true,
            autoplay_next: true,
            invert_timeline_wheel: false,
            progress_line: true,
            always_on_top: "off".into(),
            borderless: true,
            repeat: "off".into(),
            screenshot_dir: String::new(),
            screenshot_include_subs: true,
            dock_theme: "minimal".into(),
            dock_position: "bottom".into(),
            dock_opacity: 1.0,
            dock_size: 1.0,
            thumbnail_size: 160.0,
            open_in_new_window: false,
            link_type_enabled: false,
            after_playback: "nothing".into(),
            ambient_glow: "off".into(),
            use_language_rules: false,
            audio_languages: Vec::new(),
            subtitle_languages: Vec::new(),
            subs_with_matching_audio: "forced".into(),
            subs_when_no_match: "none".into(),
            skip_intro: false,
            skip_recap: false,
            skip_credits: false,
            upscale_preset: "off".into(),
            subtitle_style: SubtitleStyle::default(),
            keymap: default_keymap(),
            shares: Vec::new(),
            media_servers: Vec::new(),
            library_sources: Vec::new(),
            library_volumes: Vec::new(),
            library_scan_on_open: true,
            library_scan_stamps: Vec::new(),
            check_updates_at_start: false,
            last_update_check: 0,
        }
    }
}

/// F5.2: a language code is 2 or 3 lowercase ASCII letters; at most 8 per
/// list, no duplicates, the order kept.
pub fn clean_languages(list: &mut Vec<String>) {
    let mut out: Vec<String> = Vec::new();
    for item in list.iter() {
        let code = item.trim().to_ascii_lowercase();
        let ok = (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase());
        if ok && !out.contains(&code) && out.len() < 8 {
            out.push(code);
        }
    }
    *list = out;
}

/// F5.2: the mpv options the language rules become. An empty vector means
/// "leave mpv alone", which is exactly Phase 3's track choice.
pub fn language_options(settings: &Settings) -> Vec<(&'static str, String)> {
    if !settings.use_language_rules {
        return Vec::new();
    }
    let matching = match settings.subs_with_matching_audio.as_str() {
        "none" => "no",
        "any" => "yes",
        _ => "forced",
    };
    let mut options = vec![
        ("alang", settings.audio_languages.join(",")),
        ("slang", settings.subtitle_languages.join(",")),
        ("subs-with-matching-audio", matching.to_string()),
    ];
    match settings.subs_when_no_match.as_str() {
        // The file's own default track, forced subtitles included.
        "default" => {
            options.push(("subs-fallback", "default".to_string()));
            options.push(("subs-fallback-forced", "yes".to_string()));
        }
        // No subtitle at all when none of my languages exists.
        _ => {
            options.push(("subs-fallback", "no".to_string()));
            options.push(("subs-fallback-forced", "no".to_string()));
        }
    }
    options
}

fn valid_hex_color(value: &str) -> bool {
    let bytes = value.trim().as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return false;
    }
    bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

impl Settings {
    pub fn validate(&mut self) {
        self.version = 1;
        if !matches!(self.theme.as_str(), "system" | "dark" | "light") {
            self.theme = "system".into();
        }
        if !valid_hex_color(&self.accent) {
            self.accent = "#f5b45c".into();
        }
        if !self.volume.is_finite() {
            self.volume = 100.0;
        }
        self.volume = self.volume.clamp(0.0, 200.0);
        if !self.speed.is_finite() {
            self.speed = 1.0;
        }
        self.speed = self.speed.clamp(0.25, 4.0);
        if !matches!(self.always_on_top.as_str(), "off" | "always" | "playing") {
            self.always_on_top = "off".into();
        }
        if !matches!(self.repeat.as_str(), "off" | "one" | "all") {
            self.repeat = "off".into();
        }
        if !matches!(self.dock_theme.as_str(), "minimal" | "classic") {
            self.dock_theme = "minimal".into();
        }
        if !matches!(self.dock_position.as_str(), "bottom" | "top") {
            self.dock_position = "bottom".into();
        }
        if !self.dock_opacity.is_finite() {
            self.dock_opacity = 1.0;
        }
        self.dock_opacity = self.dock_opacity.clamp(0.35, 1.0);
        if !self.dock_size.is_finite() {
            self.dock_size = 1.0;
        }
        self.dock_size = self.dock_size.clamp(0.8, 1.4);
        if !self.thumbnail_size.is_finite() {
            self.thumbnail_size = 160.0;
        }
        self.thumbnail_size = self.thumbnail_size.clamp(64.0, 320.0);
        if !matches!(self.after_playback.as_str(), "nothing" | "pause" | "close" | "shutdown") {
            self.after_playback = "nothing".into();
        }
        if !matches!(
            self.ambient_glow.as_str(),
            "off" | "soft" | "medium" | "strong"
        ) {
            self.ambient_glow = "off".into();
        }
        clean_languages(&mut self.audio_languages);
        clean_languages(&mut self.subtitle_languages);
        if !matches!(self.subs_with_matching_audio.as_str(), "none" | "forced" | "any") {
            self.subs_with_matching_audio = "forced".into();
        }
        if !matches!(self.subs_when_no_match.as_str(), "none" | "default") {
            self.subs_when_no_match = "none".into();
        }
        if crate::upscale::preset_files(&self.upscale_preset).is_none() {
            self.upscale_preset = "off".into();
        }        self.subtitle_style.font_size = self.subtitle_style.font_size.clamp(20.0, 100.0);
        self.subtitle_style.border_size = self.subtitle_style.border_size.clamp(0.0, 8.0);
        self.subtitle_style.shadow_offset = self.subtitle_style.shadow_offset.clamp(0.0, 8.0);
        self.subtitle_style.position = self.subtitle_style.position.clamp(0.0, 150.0);
        if !valid_hex_color(&self.subtitle_style.color) {
            self.subtitle_style.color = "#FFFFFF".into();
        }
        if !valid_hex_color(&self.subtitle_style.border_color) {
            self.subtitle_style.border_color = "#000000".into();
        }
        if self.keymap.is_empty() {
            self.keymap = default_keymap();
        }
        self.keymap = validate_keymap(std::mem::take(&mut self.keymap));
        clean_shares(&mut self.shares);
        clean_servers(&mut self.media_servers);
        self.library_sources = clean_sources(std::mem::take(&mut self.library_sources));
        // Untracking a folder forgets its disk, so it can be tracked anew.
        let sources = &self.library_sources;
        self.library_volumes
            .retain(|kept| sources.iter().any(|source| same_source(source, &kept.path)));
    }

    pub fn volume_of(&self, source: &str) -> Option<&str> {
        self.library_volumes
            .iter()
            .find(|kept| same_source(&kept.path, source))
            .map(|kept| kept.volume.as_str())
    }

    /// Remember the disk of a tracked folder, unless one is known already.
    pub fn remember_volume(&mut self, source: &str, volume: String) {
        if self.volume_of(source).is_none() {
            self.library_volumes.push(SourceVolume { path: source.to_string(), volume });
            self.validate();
        }
    }
}

/// J2.1: a shared folder's path. Only a `\\server\share` form is kept (also a
/// deeper path pasted from File Explorer); no web address, no device path.
pub fn clean_share_path(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        return None;
    }
    let slashed = trimmed.replace('/', "\\");
    if !slashed.starts_with("\\\\") {
        return None;
    }
    let lowered = slashed.to_ascii_lowercase();
    if lowered.starts_with("\\\\?\\") || lowered.starts_with("\\\\.\\") {
        return None;
    }
    let parts: Vec<&str> = slashed
        .trim_start_matches('\\')
        .split('\\')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() < 2 {
        return None;
    }
    // A host name and a share name: no colon, no wildcard, no whitespace-only.
    if parts.iter().any(|part| {
        part.trim().is_empty()
            || part.contains(':')
            || part.contains('*')
            || part.contains('?')
            || part.contains('"')
            || part.contains('<')
            || part.contains('>')
            || part.contains('|')
    }) {
        return None;
    }
    Some(format!("\\\\{}", parts.join("\\")))
}

/// At most 20 shares, each with a name (made from the path when empty) and a
/// `\\server\share` path; the same path twice is one entry.
pub fn clean_shares(list: &mut Vec<Share>) {
    let mut out: Vec<Share> = Vec::new();
    for share in std::mem::take(list) {
        let Some(path) = clean_share_path(&share.path) else {
            continue;
        };
        if out.iter().any(|kept| kept.path.eq_ignore_ascii_case(&path)) {
            continue;
        }
        let mut name = share.name.trim().chars().take(60).collect::<String>();
        if name.is_empty() {
            name = path
                .trim_start_matches("\\\\")
                .rsplit('\\')
                .next()
                .unwrap_or("Share")
                .to_string();
        }
        out.push(Share { name, path });
        if out.len() >= 20 {
            break;
        }
    }
    *list = out;
}

/// J2.5: at most 20 servers, each an `http`/`https` description address.
pub fn clean_servers(list: &mut Vec<MediaServer>) {
    let mut out: Vec<MediaServer> = Vec::new();
    for server in std::mem::take(list) {
        let text = server.description.trim();
        let ok = text.starts_with("http://") || text.starts_with("https://");
        if !ok || text.len() > 2000 {
            continue;
        }
        if out.iter().any(|kept| kept.description == text) {
            continue;
        }
        let name: String = server
            .name
            .trim()
            .chars()
            .take(60)
            .collect::<String>();
        let name = if name.is_empty() {
            "Media server".to_string()
        } else {
            name
        };
        out.push(MediaServer {
            name,
            description: text.to_string(),
        });
        if out.len() >= 20 {
            break;
        }
    }
    *list = out;
}

pub const MAX_SOURCES: usize = 20;

/// One library folder's path: on a drive, or on a network share. The slash at
/// the end goes, except on a drive's root, so one folder has one spelling.
fn clean_source_path(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !trimmed.contains(":\\") {
        return clean_share_path(trimmed);
    }
    let bare = trimmed.trim_end_matches('\\');
    Some(if bare.ends_with(':') { format!("{bare}\\") } else { bare.to_string() })
}

/// Whether two texts name the same library folder, the way Windows compares.
pub fn same_source(a: &str, b: &str) -> bool {
    let key = |text: &str| {
        crate::library::same_file_key(Path::new(text.trim()))
            .trim_end_matches('\\')
            .to_string()
    };
    key(a) == key(b)
}

/// G4.1: at most 20 library folders, absolute, no duplicates.
pub fn clean_sources(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for source in list {
        let Some(text) = clean_source_path(&source) else {
            continue;
        };
        if out.iter().any(|kept| same_source(kept, &text)) {
            continue;
        }
        out.push(text);
        if out.len() >= MAX_SOURCES {
            break;
        }
    }
    out
}

pub fn load_from(path: &Path) -> Settings {
    let mut settings = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .unwrap_or_default();
    settings.validate();
    settings
}

pub fn save_to(path: &Path, settings: &Settings) -> Result<(), String> {
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    crate::paths::write_atomic(path, &json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_theme_defaults_to_minimal_and_keeps_classic() {
        let load = |json: &str| {
            let mut settings: Settings = serde_json::from_str(json).unwrap();
            settings.validate();
            settings.dock_theme
        };
        assert_eq!(load("{}"), "minimal", "a file from 0.8.1 has no dock theme");
        assert_eq!(load(r#"{"dockTheme":"classic"}"#), "classic");
        assert_eq!(load(r#"{"dockTheme":"neon"}"#), "minimal");
    }

    #[test]
    fn language_codes_are_cleaned_and_capped() {
        let mut list = vec![
            "EN".to_string(),
            "eng".to_string(),
            "e".to_string(),
            "english".to_string(),
            "en".to_string(),
            "fr".to_string(),
            "1x".to_string(),
            " EN ".to_string(),
        ];
        clean_languages(&mut list);
        assert_eq!(list, vec!["en".to_string(), "eng".to_string(), "fr".to_string()]);
        let mut many: Vec<String> = (0..12).map(|i| format!("{}{}", (b'a' + i) as char, (b'a' + i) as char)).collect();
        clean_languages(&mut many);
        assert_eq!(many.len(), 8, "at most 8 languages per list");
    }

    #[test]
    fn the_language_rules_become_the_five_mpv_options() {
        let mut settings = Settings::default();
        assert!(
            language_options(&settings).is_empty(),
            "off must leave every option alone, exactly as in Phase 3"
        );
        settings.use_language_rules = true;
        settings.audio_languages = vec!["eng".into(), "jpn".into()];
        settings.subtitle_languages = vec!["eng".into()];
        let options = language_options(&settings);
        let map: std::collections::HashMap<_, _> = options.iter().cloned().collect();
        assert_eq!(map.get("alang"), Some(&"eng,jpn".to_string()));
        assert_eq!(map.get("slang"), Some(&"eng".to_string()));
        assert_eq!(
            map.get("subs-with-matching-audio"),
            Some(&"forced".to_string()),
            "only forced subtitles by default"
        );
        assert_eq!(map.get("subs-fallback"), Some(&"no".to_string()));
        assert_eq!(map.get("subs-fallback-forced"), Some(&"no".to_string()));

        settings.subs_with_matching_audio = "none".into();
        settings.subs_when_no_match = "default".into();
        let map: std::collections::HashMap<_, _> =
            language_options(&settings).into_iter().collect();
        assert_eq!(map.get("subs-with-matching-audio"), Some(&"no".to_string()));
        assert_eq!(map.get("subs-fallback"), Some(&"default".to_string()));
        assert_eq!(map.get("subs-fallback-forced"), Some(&"yes".to_string()));

        // A value the page made up is clamped by validate().
        let mut bad = Settings::default();
        bad.subs_with_matching_audio = "sometimes".into();
        bad.subs_when_no_match = "maybe".into();
        bad.audio_languages = vec!["English".into()];
        bad.validate();
        assert_eq!(bad.subs_with_matching_audio, "forced");
        assert_eq!(bad.subs_when_no_match, "none");
        assert!(bad.audio_languages.is_empty());
    }

    #[test]
    fn defaults_are_sane() {
        let settings = Settings::default();
        assert_eq!(settings.theme, "system");
        assert_eq!(settings.keymap.len(), crate::keys::ACTIONS.len());
        assert_eq!(settings.subtitle_style.position, 95.0);
        assert!(settings.resume_enabled);
    }

    #[test]
    fn validate_clamps_and_repairs() {
        let mut settings = Settings {
            theme: "neon".into(),
            accent: "not-a-colour".into(),
            volume: 900.0,
            speed: 0.0,
            repeat: "sometimes".into(),
            ..Default::default()
        };
        settings.subtitle_style.position = 400.0;
        settings.validate();
        assert_eq!(settings.theme, "system");
        assert_eq!(settings.accent, "#f5b45c");
        assert_eq!(settings.volume, 200.0);
        assert_eq!(settings.speed, 0.25);
        assert_eq!(settings.repeat, "off");
        assert_eq!(settings.subtitle_style.position, 150.0);
    }

    #[test]
    fn missing_fields_get_defaults() {
        let json = r#"{"theme":"light","volume":55}"#;
        let mut settings: Settings = serde_json::from_str(json).unwrap();
        settings.validate();
        assert_eq!(settings.theme, "light");
        assert_eq!(settings.volume, 55.0);
        assert_eq!(settings.keymap.len(), crate::keys::ACTIONS.len());
        assert!(settings.progress_line);
    }

    #[test]
    fn round_trip_through_a_file() {
        let dir = std::env::temp_dir().join(format!("goose-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut settings = Settings::default();
        settings.theme = "dark".into();
        settings.volume = 150.0;
        save_to(&path, &settings).unwrap();
        let loaded = load_from(&path);
        assert_eq!(loaded.theme, "dark");
        assert_eq!(loaded.volume, 150.0);
        assert_eq!(loaded.keymap, settings.keymap);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_json_falls_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("goose-settings-broken-{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(&path, "{ this is not json").unwrap();
        let loaded = load_from(&path);
        assert_eq!(loaded.theme, "system");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
