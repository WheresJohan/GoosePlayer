//! H5 — the sleep timer's deadline lives in Rust.
//!
//! A browser timer is throttled once the window is hidden, so an unattended
//! sleep timer would fire late (or not at all). This thread owns the deadline
//! and performs the action itself; the webview only displays the state and
//! hears `goose:sleep-fired` when it next processes events.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager};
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
        match action.as_str() {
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
                let _ = std::process::Command::new(crate::system32_exe("shutdown.exe"))
                    .args(["/s", "/t", "30"])
                    .spawn();
            }
            _ => {}
        }
        let _ = app.emit_to("main", "goose:sleep-fired", action);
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
}
