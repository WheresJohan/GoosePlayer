//! H5 — the sleep timer's deadline lives in Rust.
//!
//! A browser timer is throttled once the window is hidden, so an unattended
//! sleep timer would fire late (or not at all). This thread owns the deadline
//! and performs the action itself; the webview only displays the state and
//! hears `goose:sleep-fired` when it next processes events.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};
use tauri_plugin_libmpv::MpvExt;

static GENERATION: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn normalise(action: &str) -> String {
    match action {
        "pause" | "close" | "shutdown" => action.to_string(),
        _ => "nothing".to_string(),
    }
}

/// Call from a worker thread without holding playback locks. The caller must
/// recheck its timer or playback state after the user answers.
pub(crate) fn confirm_shutdown(app: &AppHandle) -> bool {
    if cfg!(test) || crate::guard::is_test_run() {
        return false;
    }
    let Some(window) = app.get_window("main") else {
        return false;
    };
    let answer = app
        .dialog()
        .message("Shut down the PC in 30 seconds? Save any open work first.")
        .title("GoosePlayer")
        .parent(&window)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancel)
        .blocking_show_with_result();
    answer == MessageDialogResult::Yes
}

/// A superseded timer must neither shut down the PC nor mark its successor fired.
fn shutdown_on_expiry(
    generation: u64,
    current: &AtomicU64,
    ask: impl FnOnce() -> bool,
    schedule: impl FnOnce() -> Result<(), String>,
) -> Option<&'static str> {
    let accepted = ask();
    if current.load(Ordering::SeqCst) != generation {
        return None;
    }
    if accepted && schedule().is_ok() {
        Some("shutdown")
    } else {
        Some("nothing")
    }
}

/// Arm (or re-arm) the timer for an absolute wall-clock deadline.
#[tauri::command]
pub fn sleep_start(app: AppHandle, ends_at: i64, action: String) -> Result<(), String> {
    let action = normalise(&action);
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        loop {
            if GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            let left = ends_at.saturating_sub(now_ms());
            if left <= 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(left.min(200) as u64));
        }
        if GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        let mut fired = action.as_str();
        match fired {
            "pause" => {
                let _ = app.mpv().command(
                    "set",
                    &vec![serde_json::json!("pause"), serde_json::json!("yes")],
                    "main",
                );
            }
            "close" => {
                // Closing the window runs the normal save-and-exit path; the
                // engine's watchdog finishes the process if mpv stalls.
                if let Some(window) = app.get_window("main") {
                    let _ = window.close();
                }
            }
            "shutdown" => {
                let Some(result) = shutdown_on_expiry(
                    generation,
                    &GENERATION,
                    || confirm_shutdown(&app),
                    #[cfg(not(test))]
                    || crate::shutdown_pc(30),
                    #[cfg(test)]
                    || panic!("tests cannot schedule shutdown"),
                ) else {
                    return;
                };
                fired = result;
            }
            _ => {}
        }
        if GENERATION.load(Ordering::SeqCst) == generation {
            let _ = app.emit_to("main", "goose:sleep-fired", fired);
        }
    });
    Ok(())
}

/// Disarm the timer (cancel, pause, or a new deadline).
#[tauri::command]
pub fn sleep_cancel() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_actions_survive() {
        assert_eq!(normalise("pause"), "pause");
        assert_eq!(normalise("close"), "close");
        assert_eq!(normalise("shutdown"), "shutdown");
        assert_eq!(normalise("rm -rf"), "nothing");
        assert_eq!(normalise(""), "nothing");
    }

    #[test]
    fn only_an_accepted_and_scheduled_shutdown_offers_cancellation() {
        let current = AtomicU64::new(1);
        let refused = shutdown_on_expiry(1, &current, || false, || panic!("declined"));
        assert_eq!(refused, Some("nothing"));
        let failed = shutdown_on_expiry(1, &current, || true, || Err("failed".into()));
        assert_eq!(failed, Some("nothing"));
        let accepted = shutdown_on_expiry(1, &current, || true, || Ok(()));
        assert_eq!(accepted, Some("shutdown"));
    }

    #[test]
    fn replacing_or_cancelling_the_timer_while_asking_discards_the_reply() {
        for answer in [false, true] {
            let current = AtomicU64::new(1);
            let result = shutdown_on_expiry(
                1,
                &current,
                || {
                    current.fetch_add(1, Ordering::SeqCst);
                    answer
                },
                || panic!("superseded"),
            );
            assert_eq!(result, None);
        }
    }
}
