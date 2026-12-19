//! Read Windows' own media-session list (`GlobalSystemMediaTransportControls`).
//!
//! This is the proof hook behind `gooseplayer.exe --smtc-probe <name.json>
//! <title>`: it asks Windows which media sessions exist and their transport
//! status, so the app's SMTC integration can be checked from outside the
//! process.
//!
//! G4/H3: a proof hook never presses the session Windows calls "current". It
//! picks the session out of `GetSessions()` by app id **and** by the title the
//! script passes, and presses only when exactly one session matches both.
//! `webview2` in an app id also matches other programs that use WebView2; the
//! title closes that. A hook writes no title at all, not even one of our own
//! app id: for each session it writes the app id, the state and one boolean,
//! `title_matches`, against the title the script passed. The list is written
//! before a press.

use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;

/// What a list of (app id, title) says about the requested title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    None,
    One(usize),
    Several(usize),
}

/// Only GoosePlayer and the view's WebView2 are ours to press.
fn is_our_session(app_id: &str) -> bool {
    let id = app_id.to_lowercase();
    id.contains("gooseplayer") || id.contains("msedgewebview2") || id.contains("webview2")
}

/// The pure match: our app id and the exact title. An empty title matches
/// nothing, so a script that forgets the title presses nothing.
fn pick_session(sessions: &[(String, String)], title: &str) -> Pick {
    if title.is_empty() {
        return Pick::None;
    }
    let hits: Vec<usize> = sessions
        .iter()
        .enumerate()
        .filter(|(_, (app_id, session_title))| is_our_session(app_id) && session_title == title)
        .map(|(index, _)| index)
        .collect();
    match hits.len() {
        0 => Pick::None,
        1 => Pick::One(hits[0]),
        count => Pick::Several(count),
    }
}

fn com() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        )
        .ok();
    }
}

/// The session list, with no title text in it.
pub fn probe(title: &str) -> String {
    com();
    let mut sessions = Vec::new();
    match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|operation| operation.get())
    {
        Ok(manager) => {
            let current = manager
                .GetCurrentSession()
                .ok()
                .and_then(|session| session.SourceAppUserModelId().ok())
                .map(|id| id.to_string())
                .unwrap_or_default();
            match manager.GetSessions() {
                Ok(list) => {
                    for session in list {
                        let app_id = session
                            .SourceAppUserModelId()
                            .map(|id| id.to_string())
                            .unwrap_or_default();
                        let playing = session
                            .GetPlaybackInfo()
                            .and_then(|info| info.PlaybackStatus())
                            .map(|status| format!("{status:?}"))
                            .unwrap_or_default();
                        // H3.3: the title is compared in Rust and never written,
                        // also not for our own app id.
                        let matches = is_our_session(&app_id) && session_title(&session) == title;
                        sessions.push(serde_json::json!({
                            "appId": app_id,
                            "status": playing,
                            "current": !current.is_empty() && app_id == current,
                            "titleMatches": matches,
                        }));
                    }
                }
                Err(error) => {
                    return serde_json::json!({ "error": format!("{error}"), "sessions": [] }).to_string()
                }
            }
        }
        Err(error) => {
            return serde_json::json!({ "error": format!("{error}"), "sessions": [] }).to_string()
        }
    }
    serde_json::json!({ "sessions": sessions }).to_string()
}

/// Read one session's title, only for a session that may be ours. The text is
/// compared at once and never stored, logged or written.
fn session_title(
    session: &windows::Media::Control::GlobalSystemMediaTransportControlsSession,
) -> String {
    session
        .TryGetMediaPropertiesAsync()
        .and_then(|operation| operation.get())
        .and_then(|props| props.Title())
        .map(|t| t.to_string())
        .unwrap_or_default()
}


#[derive(Debug, Clone, Copy)]
pub enum Action {
    Toggle,
    Next,
    Previous,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::Toggle => "toggle",
            Action::Next => "next",
            Action::Previous => "previous",
        }
    }
}

/// One press, chosen by app id and exact title out of every session. `goose_only`
/// narrows the app id to GoosePlayer itself (the `--smtc-toggle` hook), never
/// the view's WebView2. `before_press` receives the answer without the press
/// result, so a hook can write the list before anything is pressed.
fn press(
    title: &str,
    action: Action,
    goose_only: bool,
    before_press: &dyn Fn(&str),
) -> String {
    com();
    let manager = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|operation| operation.get())
    {
        Ok(manager) => manager,
        Err(error) => return serde_json::json!({ "error": format!("{error}") }).to_string(),
    };
    let list = match manager.GetSessions() {
        Ok(list) => list,
        Err(error) => return serde_json::json!({ "error": format!("{error}") }).to_string(),
    };

    let mut sessions = Vec::new();
    let mut listed = Vec::new();
    for session in list {
        let app_id = session
            .SourceAppUserModelId()
            .map(|id| id.to_string())
            .unwrap_or_default();
        let status = session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .map(|status| format!("{status:?}"))
            .unwrap_or_default();
        let own = is_our_session(&app_id) && (!goose_only || app_id.to_lowercase().contains("gooseplayer"));
        // Compare a title only for a session that may be ours; never write it.
        let matches = is_our_session(&app_id) && !title.is_empty() && session_title(&session) == title;
        let entry = serde_json::json!({
            "appId": app_id,
            "status": status,
            "eligible": own,
            "titleMatches": matches,
        });
        listed.push((
            app_id.clone(),
            if matches { title.to_string() } else { String::new() },
        ));
        sessions.push((session, entry));
    }

    let pick = if goose_only {
        // Re-run the pure match with only GoosePlayer's own sessions eligible.
        let narrowed: Vec<(String, String)> = listed
            .iter()
            .map(|(app_id, session_title)| {
                let eligible = app_id.to_lowercase().contains("gooseplayer");
                (
                    if eligible { app_id.clone() } else { String::new() },
                    session_title.clone(),
                )
            })
            .collect();
        pick_session(&narrowed, title)
    } else {
        pick_session(&listed, title)
    };

    let mut answer = serde_json::json!({
        "action": action.name(),
        "gooseOnly": goose_only,
        "sessions": sessions.iter().map(|(_, entry)| entry.clone()).collect::<Vec<_>>(),
    });
    before_press(&answer.to_string());

    let result = match pick {
        Pick::One(index) => {
            let session = &sessions[index].0;
            let action_result = match action {
                Action::Toggle => session.TryTogglePlayPauseAsync(),
                Action::Next => session.TrySkipNextAsync(),
                Action::Previous => session.TrySkipPreviousAsync(),
            };
            match action_result.and_then(|operation| operation.get()) {
                Ok(handled) => serde_json::json!({
                    "pressed": true,
                    "handled": handled,
                    "matched": 1,
                }),
                Err(error) => serde_json::json!({
                    "pressed": true,
                    "error": format!("{error}"),
                    "matched": 1,
                }),
            }
        }
        Pick::None => serde_json::json!({
            "pressed": false,
            "matched": 0,
            "reason": "no session has our app id and the title the script passed; nothing was pressed",
        }),
        Pick::Several(count) => serde_json::json!({
            "pressed": false,
            "matched": count,
            "reason": "more than one session has our app id and that title; nothing was pressed",
        }),
    };

    if let serde_json::Value::Object(fields) = result {
        for (key, value) in fields {
            answer[key] = value;
        }
    }
    answer.to_string()
}

/// Press next or previous on our session by app id and title.
pub fn skip_session(title: &str, next: bool, before_press: &dyn Fn(&str)) -> String {
    press(
        title,
        if next { Action::Next } else { Action::Previous },
        false,
        before_press,
    )
}

/// Press play/pause on this app's own session, so a transport button can be
/// proved end to end without touching any other media app on the machine.
pub fn toggle_own_session(title: &str, before_press: &dyn Fn(&str)) -> String {
    press(title, Action::Toggle, true, before_press)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn session(app_id: &str, title: &str) -> (String, String) {
        (app_id.to_string(), title.to_string())
    }

    #[test]
    fn only_our_app_ids_are_eligible() {
        assert!(is_our_session("gooseplayer.exe"));
        assert!(is_our_session("Microsoft.msedgewebview2.1234"));
        assert!(is_our_session("Vendor.WebView2.Host"));
        assert!(!is_our_session("Vivaldi.Q3JHNTVZV4NRZ2FJ4BSJUZV5HQ"));
        assert!(!is_our_session("Spotify.exe"));
        assert!(!is_our_session(""));
    }

    #[test]
    fn a_session_is_picked_by_app_id_and_title_only() {
        // The owner's player has the same title but is not ours.
        assert_eq!(
            pick_session(
                &[
                    session("Vivaldi.Q3JHNTVZV4NRZ2FJ4BSJUZV5HQ", "Me at the zoo"),
                    session("gooseplayer.exe", "Me at the zoo"),
                ],
                "Me at the zoo"
            ),
            Pick::One(1)
        );
        // Our app id, another title: not this session.
        assert_eq!(
            pick_session(&[session("gooseplayer.exe", "plain.mkv")], "Me at the zoo"),
            Pick::None
        );
        // No title means no press at all.
        assert_eq!(
            pick_session(&[session("gooseplayer.exe", "")], ""),
            Pick::None
        );
        // Exactly one of two WebView2 hosts: ours by title.
        assert_eq!(
            pick_session(
                &[
                    session("Microsoft.msedgewebview2.1", "Another video"),
                    session("Microsoft.msedgewebview2.2", "Me at the zoo"),
                ],
                "Me at the zoo"
            ),
            Pick::One(1)
        );
        // Two sessions with both app id and title: never guess.
        assert_eq!(
            pick_session(
                &[
                    session("gooseplayer.exe", "Me at the zoo"),
                    session("Microsoft.msedgewebview2.1", "Me at the zoo"),
                ],
                "Me at the zoo"
            ),
            Pick::Several(2)
        );
        // A non-WebView2 app with the title is never a candidate.
        assert_eq!(
            pick_session(&[session("Spotify.exe", "Me at the zoo")], "Me at the zoo"),
            Pick::None
        );
    }
}
