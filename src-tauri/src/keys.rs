use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeyBinding {
    pub action: String,
    pub label: String,
    pub group: String,
    pub chords: Vec<String>,
    pub editable: bool,
}

pub struct ActionDef {
    pub action: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub defaults: &'static [&'static str],
    pub editable: bool,
}

/// The one list of player actions. The frontend dispatches on these ids and
/// shows these labels; defaults and conflict checks live here.
pub const ACTIONS: &[ActionDef] = &[
    ActionDef { action: "play-pause", label: "Play / pause", group: "Playback", defaults: &["Space", "K"], editable: true },
    ActionDef { action: "seek-back-10", label: "Back 10 seconds", group: "Playback", defaults: &["J"], editable: true },
    ActionDef { action: "seek-forward-10", label: "Forward 10 seconds", group: "Playback", defaults: &["L"], editable: true },
    ActionDef { action: "seek-back-5", label: "Back 5 seconds", group: "Playback", defaults: &["ArrowLeft"], editable: true },
    ActionDef { action: "seek-forward-5", label: "Forward 5 seconds", group: "Playback", defaults: &["ArrowRight"], editable: true },
    ActionDef { action: "seek-back-1", label: "Back 1 second", group: "Playback", defaults: &["Shift+ArrowLeft"], editable: true },
    ActionDef { action: "seek-forward-1", label: "Forward 1 second", group: "Playback", defaults: &["Shift+ArrowRight"], editable: true },
    ActionDef { action: "volume-up", label: "Volume up", group: "Playback", defaults: &["ArrowUp"], editable: true },
    ActionDef { action: "volume-down", label: "Volume down", group: "Playback", defaults: &["ArrowDown"], editable: true },
    ActionDef { action: "mute", label: "Mute", group: "Playback", defaults: &["M"], editable: true },
    ActionDef { action: "speed-down", label: "Slower", group: "Playback", defaults: &["["], editable: true },
    ActionDef { action: "speed-up", label: "Faster", group: "Playback", defaults: &["]"], editable: true },
    ActionDef { action: "hold-2x", label: "Hold for 2x speed", group: "Playback", defaults: &["H"], editable: true },
    ActionDef { action: "frame-back", label: "Previous frame", group: "Playback", defaults: &[","], editable: true },
    ActionDef { action: "frame-forward", label: "Next frame", group: "Playback", defaults: &["."], editable: true },
    ActionDef { action: "seek-percent-0", label: "Jump to 0%", group: "Seeking", defaults: &["0"], editable: true },
    ActionDef { action: "seek-percent-1", label: "Jump to 10%", group: "Seeking", defaults: &["1"], editable: true },
    ActionDef { action: "seek-percent-2", label: "Jump to 20%", group: "Seeking", defaults: &["2"], editable: true },
    ActionDef { action: "seek-percent-3", label: "Jump to 30%", group: "Seeking", defaults: &["3"], editable: true },
    ActionDef { action: "seek-percent-4", label: "Jump to 40%", group: "Seeking", defaults: &["4"], editable: true },
    ActionDef { action: "seek-percent-5", label: "Jump to 50%", group: "Seeking", defaults: &["5"], editable: true },
    ActionDef { action: "seek-percent-6", label: "Jump to 60%", group: "Seeking", defaults: &["6"], editable: true },
    ActionDef { action: "seek-percent-7", label: "Jump to 70%", group: "Seeking", defaults: &["7"], editable: true },
    ActionDef { action: "seek-percent-8", label: "Jump to 80%", group: "Seeking", defaults: &["8"], editable: true },
    ActionDef { action: "seek-percent-9", label: "Jump to 90%", group: "Seeking", defaults: &["9"], editable: true },
    ActionDef { action: "chapter-prev", label: "Previous chapter", group: "Seeking", defaults: &["PageUp"], editable: true },
    ActionDef { action: "chapter-next", label: "Next chapter", group: "Seeking", defaults: &["PageDown"], editable: true },
    ActionDef { action: "skip-chapter", label: "Skip intro, recap or credits", group: "Seeking", defaults: &["S"], editable: true },
    ActionDef { action: "file-prev", label: "Previous file", group: "Seeking", defaults: &["P"], editable: true },
    ActionDef { action: "file-next", label: "Next file", group: "Seeking", defaults: &["N"], editable: true },
    ActionDef { action: "fullscreen", label: "Fullscreen", group: "View", defaults: &["F"], editable: true },
    ActionDef { action: "stats", label: "Media info and live stats", group: "View", defaults: &["I"], editable: true },
    ActionDef { action: "subtitles", label: "Subtitles on / off", group: "Subtitles", defaults: &["C"], editable: true },
    ActionDef { action: "find-subtitles", label: "Find subtitles", group: "Subtitles", defaults: &["Shift+S"], editable: true },
    ActionDef { action: "export-clip", label: "Export clip", group: "App", defaults: &["Shift+E"], editable: true },
    ActionDef { action: "help", label: "Shortcut cheat sheet", group: "View", defaults: &["?"], editable: true },
    ActionDef { action: "command-palette", label: "Command palette", group: "App", defaults: &["Ctrl+K"], editable: true },
    ActionDef { action: "youtube", label: "YouTube", group: "App", defaults: &["Ctrl+Y"], editable: true },
    ActionDef { action: "quick-settings", label: "Quick settings drawer", group: "View", defaults: &["Q"], editable: true },
    ActionDef { action: "settings-full", label: "Settings", group: "App", defaults: &["Ctrl+Q"], editable: true },
    ActionDef { action: "queue-panel", label: "Play queue", group: "View", defaults: &["Ctrl+Shift+Q"], editable: true },
    ActionDef { action: "history-panel", label: "Play history", group: "View", defaults: &["Ctrl+H"], editable: true },
    ActionDef { action: "mini-player", label: "Mini player", group: "Window", defaults: &["Ctrl+Shift+M"], editable: true },
    ActionDef { action: "sleep-timer", label: "Sleep timer", group: "Playback", defaults: &["Ctrl+Shift+T"], editable: true },
    ActionDef { action: "open-file", label: "Open file", group: "App", defaults: &["Ctrl+O"], editable: true },
    ActionDef { action: "open-url", label: "Open a link", group: "App", defaults: &["Ctrl+U"], editable: true },
    ActionDef { action: "go-to-time", label: "Go to time", group: "App", defaults: &["Ctrl+G"], editable: true },
    ActionDef { action: "screenshot", label: "Save screenshot", group: "App", defaults: &["Ctrl+S"], editable: true },
    ActionDef { action: "screenshot-copy", label: "Copy screenshot", group: "App", defaults: &["Ctrl+Shift+S"], editable: true },
    ActionDef { action: "ocr-picture", label: "Copy text from picture", group: "App", defaults: &["Shift+O"], editable: true },
    ActionDef { action: "ab-a", label: "Set A-B loop start", group: "Loop", defaults: &["A"], editable: true },
    ActionDef { action: "ab-b", label: "Set A-B loop end", group: "Loop", defaults: &["B"], editable: true },
    ActionDef { action: "ab-clear", label: "Clear A-B loop", group: "Loop", defaults: &["Shift+B"], editable: true },
    ActionDef { action: "repeat-cycle", label: "Repeat off / one / all", group: "Loop", defaults: &["R"], editable: true },
    ActionDef { action: "sub-delay-down", label: "Subtitles earlier (100 ms)", group: "Subtitles", defaults: &["Z"], editable: true },
    ActionDef { action: "sub-delay-up", label: "Subtitles later (100 ms)", group: "Subtitles", defaults: &["Shift+Z"], editable: true },
    ActionDef { action: "sub-delay-reset", label: "Reset subtitle delay", group: "Subtitles", defaults: &["Alt+Z"], editable: true },
    ActionDef { action: "audio-delay-down", label: "Audio earlier (50 ms)", group: "Audio", defaults: &["X"], editable: true },
    ActionDef { action: "audio-delay-up", label: "Audio later (50 ms)", group: "Audio", defaults: &["Shift+X"], editable: true },
    ActionDef { action: "audio-delay-reset", label: "Reset audio delay", group: "Audio", defaults: &["Alt+X"], editable: true },
    ActionDef { action: "window-50", label: "Window 50%", group: "Window", defaults: &["Ctrl+1"], editable: true },
    ActionDef { action: "window-100", label: "Window 100%", group: "Window", defaults: &["Ctrl+2"], editable: true },
    ActionDef { action: "window-200", label: "Window 200%", group: "Window", defaults: &["Ctrl+3"], editable: true },
];

pub fn default_keymap() -> Vec<KeyBinding> {
    ACTIONS
        .iter()
        .map(|def| KeyBinding {
            action: def.action.to_string(),
            label: def.label.to_string(),
            group: def.group.to_string(),
            chords: def.defaults.iter().map(|c| c.to_string()).collect(),
            editable: def.editable,
        })
        .collect()
}

pub fn action_def(action: &str) -> Option<&'static ActionDef> {
    ACTIONS.iter().find(|def| def.action == action)
}

/// A chord is "Ctrl+Shift+ArrowLeft" style: modifiers first, one key last.
pub fn is_valid_chord(chord: &str) -> bool {
    let chord = chord.trim();
    if chord.is_empty() {
        return true; // unbound
    }
    if chord.len() > 40 {
        return false;
    }
    let parts: Vec<&str> = chord.split('+').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    let mut seen_modifier = [false; 4];
    for (index, part) in parts.iter().enumerate() {
        let modifier_index = match *part {
            "Ctrl" => Some(0),
            "Shift" => Some(1),
            "Alt" => Some(2),
            "Meta" => Some(3),
            _ => None,
        };
        match modifier_index {
            Some(slot) => {
                if index == parts.len() - 1 || seen_modifier[slot] {
                    return false;
                }
                seen_modifier[slot] = true;
            }
            None => {
                if index != parts.len() - 1 {
                    return false;
                }
            }
        }
    }
    true
}

/// Keep only real actions, fill in anything missing, drop unusable chords.
///
/// A default is only filled in for an action the stored map lacks, and only
/// when nobody in that stored map already owns the chord: a custom binding the
/// owner made before an action existed still wins over the new default (P6.3).
pub fn validate_keymap(input: Vec<KeyBinding>) -> Vec<KeyBinding> {
    let owned: Vec<String> = input
        .iter()
        .flat_map(|b| b.chords.iter().map(|c| c.trim().to_string()))
        .filter(|c| !c.is_empty() && is_valid_chord(c))
        .collect();
    let mut result: Vec<KeyBinding> = Vec::new();
    let mut filled: Vec<String> = Vec::new();
    for def in ACTIONS {
        let existing = input.iter().find(|b| b.action == def.action);
        let mut chords: Vec<String> = match existing {
            Some(binding) => binding
                .chords
                .iter()
                .map(|c| c.trim().to_string())
                .filter(|c| is_valid_chord(c))
                .collect(),
            None => def
                .defaults
                .iter()
                .map(|c| c.to_string())
                .filter(|c| !owned.contains(c) && !filled.contains(c))
                .collect(),
        };
        chords.retain(|c| !c.is_empty());
        if !def.editable {
            chords = def.defaults.iter().map(|c| c.to_string()).collect();
        }
        for chord in &chords {
            if !filled.contains(chord) {
                filled.push(chord.clone());
            }
        }
        result.push(KeyBinding {
            action: def.action.to_string(),
            label: def.label.to_string(),
            group: def.group.to_string(),
            chords,
            editable: def.editable,
        });
    }
    result
}

#[cfg(test)]
pub fn binding<'a>(map: &'a [KeyBinding], action: &str) -> Option<&'a KeyBinding> {
    map.iter().find(|b| b.action == action)
}

/// The label of another action already using this chord, if any.
pub fn chord_owner<'a>(map: &'a [KeyBinding], chord: &str, except: &str) -> Option<&'a KeyBinding> {
    map.iter()
        .find(|b| b.action != except && b.chords.iter().any(|c| c == chord))
}

pub fn rebind(map: &mut [KeyBinding], action: &str, chord: &str) -> Result<(), String> {
    let chord = chord.trim().to_string();
    if !is_valid_chord(&chord) {
        return Err("That is not a usable key combination.".into());
    }
    let def = action_def(action).ok_or_else(|| "Unknown action.".to_string())?;
    if !def.editable {
        return Err("This shortcut cannot be changed.".into());
    }
    if !chord.is_empty() {
        if let Some(owner) = chord_owner(map, &chord, action) {
            return Err(format!("{} is already used by \u{201c}{}\u{201d}.", chord, owner.label));
        }
    }
    let target = map
        .iter_mut()
        .find(|b| b.action == action)
        .ok_or_else(|| "Unknown action.".to_string())?;
    target.chords = if chord.is_empty() { Vec::new() } else { vec![chord] };
    Ok(())
}

pub fn reset_keymap() -> Vec<KeyBinding> {
    default_keymap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_unique_chords() {
        let map = default_keymap();
        let mut seen: Vec<&str> = Vec::new();
        for binding in &map {
            for chord in &binding.chords {
                assert!(
                    !seen.contains(&chord.as_str()),
                    "chord {chord} appears twice"
                );
                seen.push(chord);
            }
        }
    }

    #[test]
    fn validation_fills_missing_actions_and_drops_unknown_ones() {
        let map = validate_keymap(vec![KeyBinding {
            action: "made-up".into(),
            label: "Nope".into(),
            group: "Nope".into(),
            chords: vec!["Ctrl+Q".into()],
            editable: true,
        }]);
        assert_eq!(map.len(), ACTIONS.len());
        assert!(binding(&map, "made-up").is_none());
        assert_eq!(
            binding(&map, "play-pause").unwrap().chords,
            vec!["Space".to_string(), "K".to_string()]
        );
    }

    #[test]
    fn a_custom_chord_still_wins_over_a_new_default() {
        // P6.3 / code review M1: a map made before `settings-full` existed,
        // with Ctrl+Q on an action listed after it, must keep Ctrl+Q.
        let mut stored = default_keymap();
        stored.retain(|binding| binding.action != "settings-full");
        rebind(&mut stored, "queue-panel", "Ctrl+Q").unwrap();
        stored.retain(|binding| binding.action != "settings-full");
        let map = validate_keymap(stored.clone());
        assert_eq!(
            binding(&map, "queue-panel").unwrap().chords,
            vec!["Ctrl+Q".to_string()],
            "the owner's own chord stays where they put it"
        );
        assert!(
            binding(&map, "settings-full").unwrap().chords.is_empty(),
            "the new action starts unbound rather than shadowing the owner's"
        );
        // A fresh map still gets the default.
        let fresh = validate_keymap(Vec::new());
        assert_eq!(
            binding(&fresh, "settings-full").unwrap().chords,
            vec!["Ctrl+Q".to_string()]
        );
        assert_eq!(
            binding(&fresh, "queue-panel").unwrap().chords,
            vec!["Ctrl+Shift+Q".to_string()]
        );
    }

    #[test]
    fn percent_digits_are_separate_editable_actions() {
        let map = default_keymap();
        for digit in 0..10 {
            let action = format!("seek-percent-{digit}");
            let binding = binding(&map, &action).unwrap();
            assert!(binding.editable);
            assert_eq!(binding.chords, vec![digit.to_string()]);
        }
    }

    #[test]
    fn rebinding_replaces_and_clears() {
        let mut map = default_keymap();
        rebind(&mut map, "play-pause", "Ctrl+P").unwrap();
        assert_eq!(binding(&map, "play-pause").unwrap().chords, vec!["Ctrl+P".to_string()]);
        rebind(&mut map, "play-pause", "").unwrap();
        assert!(binding(&map, "play-pause").unwrap().chords.is_empty());
    }

    #[test]
    fn conflicts_are_reported_and_kept_out() {
        let mut map = default_keymap();
        let error = rebind(&mut map, "mute", "K").unwrap_err();
        assert!(error.contains("Play / pause"), "{error}");
        assert_eq!(binding(&map, "mute").unwrap().chords, vec!["M".to_string()]);
    }

    #[test]
    fn unknown_actions_are_refused() {
        let mut map = default_keymap();
        let error = rebind(&mut map, "seek-percent", "Ctrl+9").unwrap_err();
        assert_eq!(error, "Unknown action.");
    }

    #[test]
    fn chord_validation() {
        assert!(is_valid_chord("Ctrl+Shift+ArrowLeft"));
        assert!(is_valid_chord("?"));
        assert!(is_valid_chord(""));
        assert!(!is_valid_chord("Ctrl+"));
        assert!(!is_valid_chord("+K"));
        assert!(!is_valid_chord("Ctrl+Shift"));
        assert!(!is_valid_chord("A+B"));
    }

    #[test]
    fn reset_restores_the_defaults() {
        let mut map = default_keymap();
        rebind(&mut map, "mute", "Ctrl+M").unwrap();
        let map = reset_keymap();
        assert_eq!(binding(&map, "mute").unwrap().chords, vec!["M".to_string()]);
        assert!(!map.is_empty());
    }
}
