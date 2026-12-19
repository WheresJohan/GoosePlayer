//! H3 — Windows System Media Transport Controls (SMTC).
//!
//! A hidden `MediaPlayer` owns the media session; it is never given a source,
//! so it produces no audio. Its SMTC object is fed the title, play state and
//! timeline from the real libmpv instance, and its buttons are mapped back to
//! mpv commands; Next and Previous go to the page, which holds the queue. Windows shows the session in the media flyout and on the
//! hardware media keys.
//!
//! `media_sessions::probe` reads the same Windows view back, which is what
//! makes the feature provable from outside the app.

use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tauri_plugin_libmpv::MpvExt;

use crate::engine::lock;
use crate::paths;

#[derive(Debug, Clone)]
enum Command {
    State {
        title: String,
        playing: bool,
        position: f64,
        duration: f64,
    },
}

static CHANNEL: Mutex<Option<Sender<Command>>> = Mutex::new(None);

fn send(command: Command) {
    let guard = lock(&CHANNEL);
    if let Some(sender) = guard.as_ref() {
        let _ = sender.send(command);
    }
}

fn read(app: &AppHandle, name: &str) -> Option<serde_json::Value> {
    app.mpv()
        .get_property(name.to_string(), "string".to_string(), "main")
        .ok()
}

/// Start the SMTC thread. Safe to call once; later calls are ignored.
pub fn start(app: AppHandle) {
    static STARTED: Mutex<bool> = Mutex::new(false);
    {
        let mut started = lock(&STARTED);
        if *started {
            return;
        }
        *started = true;
    }
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
            .ok();
        }
        let player = match smtc_player::SmtcPlayer::new() {
            Ok(player) => player,
            Err(error) => {
                paths::log(&format!("smtc: could not open the media session: {error}"));
                return;
            }
        };
        {
            // The callback runs on the SMTC library's thread, so it only
            // queues the command; the engine thread drives mpv.
            let result = player.on_event(move |event| handle_button(&app, event));
            if let Err(error) = result {
                paths::log(&format!("smtc: button events unavailable: {error}"));
            }
        }
        let (sender, receiver) = channel::<Command>();
        {
            let mut slot = lock(&CHANNEL);
            *slot = Some(sender);
        }
        paths::log("smtc: media session ready");
        let mut last_title = String::new();
        let mut last_playing: Option<bool> = None;
        while let Ok(command) = receiver.recv() {
            let Command::State {
                title,
                playing,
                position,
                duration,
            } = command;
            if title != last_title {
                let _ = player.set_media_info(&title, "GoosePlayer", "", None);
                last_title = title;
            }
            if last_playing != Some(playing) {
                let _ = player.set_playback_status(playing);
                last_playing = Some(playing);
            }
            let _ = player.set_timeline(
                Duration::from_secs_f64(position.max(0.0)),
                Duration::from_secs_f64(duration.max(0.0)),
            );
        }
    });
}

/// The page action of a media button. The engine holds one film at a time.
fn page_action(event: smtc_player::SmtcEvent) -> Option<&'static str> {
    use smtc_player::SmtcEvent;
    match event {
        SmtcEvent::Next => Some("file-next"),
        SmtcEvent::Previous => Some("file-prev"),
        _ => None,
    }
}

/// The mpv command a media button maps to. Pure, so the map itself is tested.
fn button_command(event: smtc_player::SmtcEvent) -> Option<(&'static str, Vec<serde_json::Value>)> {
    use smtc_player::SmtcEvent;
    match event {
        SmtcEvent::Play => Some(("set", vec!["pause".into(), "no".into()])),
        SmtcEvent::Pause | SmtcEvent::Stop => Some(("set", vec!["pause".into(), "yes".into()])),
        SmtcEvent::Next | SmtcEvent::Previous => None,
    }
}

fn handle_button(app: &AppHandle, event: smtc_player::SmtcEvent) {
    if let Some(action) = page_action(event) {
        let _ = app.emit_to("main", "goose:media-key", action);
    }
    let Some((name, args)) = button_command(event) else {
        return;
    };
    if !crate::engine::submit(name, args) {
        paths::log(&format!("smtc: mpv is not ready, dropped {name}"));
    }
}

/// Called from the 1 Hz stats loop: push the current state to the session.
pub fn tick(app: &AppHandle) {
    let Some(title) = read(app, "media-title").and_then(|value| value.as_str().map(|s| s.to_string())) else {
        return;
    };
    if title.trim().is_empty() {
        return;
    }
    let paused = app
        .mpv()
        .get_property("pause".to_string(), "flag".to_string(), "main")
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let position = app
        .mpv()
        .get_property("time-pos".to_string(), "double".to_string(), "main")
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0);
    let duration = app
        .mpv()
        .get_property("duration".to_string(), "double".to_string(), "main")
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0);
    send(Command::State {
        title,
        playing: !paused,
        position,
        duration,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_map_covers_every_transport_key() {
        use smtc_player::SmtcEvent;
        // Every key the session enables maps to its own command; swapping
        // Play and Pause, or renaming a command, fails here.
        assert_eq!(
            button_command(SmtcEvent::Play),
            Some(("set", vec![serde_json::json!("pause"), serde_json::json!("no")]))
        );
        assert_eq!(
            button_command(SmtcEvent::Pause),
            Some(("set", vec![serde_json::json!("pause"), serde_json::json!("yes")]))
        );
        for (event, action) in [(SmtcEvent::Next, "file-next"), (SmtcEvent::Previous, "file-prev")] {
            assert_eq!(page_action(event), Some(action));
            assert_eq!(button_command(event), None);
        }
        assert_eq!(
            button_command(SmtcEvent::Stop),
            Some(("set", vec![serde_json::json!("pause"), serde_json::json!("yes")]))
        );
    }
}
