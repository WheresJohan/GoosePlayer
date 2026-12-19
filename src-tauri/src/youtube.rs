//! K1: the real youtube.com in a child web view of the main window.
//!
//! The view has its own label (`youtube`), its own WebView2 data folder and no
//! capability at all. Only YouTube's and Google's hosts may become top-level
//! pages; every other `https` address goes to the owner's browser and every
//! other scheme is dropped, each with a short message in the player.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::webview::{
    DownloadEvent, NewWindowResponse, PageLoadEvent, PermissionResponse, WebviewBuilder,
};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl,
};
use tauri_plugin_libmpv::MpvExt;

use crate::{guard, paths};

pub const LABEL: &str = "youtube";
pub const STRIP_HEIGHT: f64 = 44.0;

const HOME: &str = "https://www.youtube.com/";

const PROBE_SCRIPT: &str = r#"(() => {
  const v = document.querySelector('video');
  return {
    href: location.href,
    title: (document.title || '').slice(0, 300),
    hasVideo: !!v,
    paused: v ? v.paused : null,
    time: v ? v.currentTime : null,
    fullscreen: !!document.fullscreenElement
  };
})()"#;

const PAUSE_SCRIPT: &str = r#"(() => {
  const v = document.querySelector('video');
  if (v && !v.paused) v.pause();
  return v ? v.paused : null;
})()"#;


#[cfg(test)]
const MINI_STYLE_ID: &str = "gp-mini-style";

const MINI_SCRIPT: &str = r#"(() => {
  const player = document.querySelector('#movie_player');
  if (!player) return false;
  if (!document.getElementById('gp-mini-style')) {
    const style = document.createElement('style');
    style.id = 'gp-mini-style';
    style.textContent = '#movie_player{position:fixed!important;inset:0!important;width:100vw!important;height:100vh!important;z-index:2147483646!important;background:#000!important}body{overflow:hidden!important}';
    document.documentElement.appendChild(style);
  }
  return true;
})()"#;

const UNMINI_SCRIPT: &str = r#"(() => {
  const style = document.getElementById('gp-mini-style');
  if (style) style.remove();
  return true;
})()"#;

#[derive(Default, Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeStatus {
    pub open: bool,
    pub visible: bool,
    pub url: String,
    pub title: String,
    pub playing: bool,
    pub time: Option<f64>,
    pub load_failed: bool,
    pub fullscreen: bool,
    /// H4: when the current load of the main frame started. Never sent to the
    /// page.
    #[serde(skip)]
    pub load_started: Option<Instant>,
}

fn status() -> &'static Mutex<YoutubeStatus> {
    static STATUS: OnceLock<Mutex<YoutubeStatus>> = OnceLock::new();
    STATUS.get_or_init(|| Mutex::new(YoutubeStatus::default()))
}

fn lock_status() -> std::sync::MutexGuard<'static, YoutubeStatus> {
    status().lock().unwrap_or_else(|p| p.into_inner())
}

/// H2: the one outside address the view asked for, waiting for a click in the
/// player. A new request replaces it; there is no queue and no timer.
fn waiting_outside() -> &'static Mutex<Option<String>> {
    static WAITING: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    WAITING.get_or_init(|| Mutex::new(None))
}

fn request_outside(app: &AppHandle, url: &Url) {
    let address: String = url.as_str().chars().take(2_000).collect();
    let host = hold_outside(&address);
    let _ = app.emit_to(
        "main",
        "goose:youtube-outside",
        serde_json::json!({ "host": host, "url": address }),
    );
    paths::log("youtube: held an outside link for a click in the player");
}

/// H2: one slot, the newest request replaces the old. Returns the host text
/// for the message: at most 80 characters, and for a longer host the END is
/// kept (a leading ellipsis), because the domain and its top level are what
/// tell one host from another.
pub fn hold_outside(address: &str) -> String {
    let address: String = address.chars().take(2_000).collect();
    *waiting_outside().lock().unwrap_or_else(|p| p.into_inner()) = Some(address.clone());
    let host = url::Url::parse(&address)
        .ok()
        .and_then(|url| url.host_str().map(|host| host.to_string()))
        .unwrap_or_else(|| "unknown".to_string());
    let count = host.chars().count();
    if count > 80 {
        format!("…{}", host.chars().skip(count - 79).collect::<String>())
    } else {
        host
    }
}

/// The address a click in the player may open, taken once whatever it is. Only
/// the tests use this; the page's button goes through
/// [`take_waiting_outside_for`], so a message that was replaced between its
/// render and the click never opens the newer request.
#[cfg(test)]
pub fn take_waiting_outside() -> Option<String> {
    waiting_outside()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
}

/// H2: the address a click in the player may open, but only when the slot
/// still holds the address the player's message names. A newer request
/// replaces the slot without the page redrawing at once, so a click on the
/// old message must not open the new address: on a mismatch the slot is left
/// as it is (the newer message still waits for its own click) and `None` is
/// returned. A match is taken once; a second call finds an empty slot.
pub fn take_waiting_outside_for(expected: &str) -> Option<String> {
    let mut slot = waiting_outside().lock().unwrap_or_else(|p| p.into_inner());
    if slot.as_deref() != Some(expected) {
        return None;
    }
    slot.take()
}


#[derive(Debug, PartialEq, Clone, Copy)]
pub enum NavDecision {
    Allowed,
    Browser,
    Drop,
}

fn blocked_host(host: &str) -> bool {
    matches!(
        host,
        "tauri.localhost" | "ipc.localhost" | "asset.localhost" | "localhost" | "127.0.0.1"
    ) || host.ends_with(".localhost")
}

/// The host list, built from the signed-out walk in the report and narrowed
/// after the owner signed in. Only YouTube's own hosts; frames inside a page
/// do not reach the navigation handler (it sees top-level requests only).
pub fn decision(url: &Url) -> NavDecision {
    if url.scheme() != "https" {
        return NavDecision::Drop;
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    if blocked_host(&host) {
        return NavDecision::Drop;
    }
    // The signed-in flow needs only accounts.google.com among Google hosts;
    // any other Google host is held for a click (the held-link bar).
    let allowed = host == "youtu.be"
        || host == "youtube.com"
        || host.ends_with(".youtube.com")
        || host == "accounts.google.com";
    if allowed {
        NavDecision::Allowed
    } else {
        NavDecision::Browser
    }
}

fn notice(app: &AppHandle, kind: &str, text: &str, diagnostic: &'static str) {
    let _ = app.emit_to("main", "goose:youtube-notice", serde_json::json!({ "kind": kind, "text": text }));
    paths::log(&format!("youtube: {kind}: {diagnostic}"));
}

fn status_event(app: &AppHandle) {
    let payload = lock_status().clone();
    let _ = app.emit_to("main", "goose:youtube-status", payload);
}

fn bounds_for(window: &tauri::Window) -> (f64, f64) {
    let size = window.inner_size().unwrap_or(tauri::PhysicalSize::new(1280, 720));
    let scale = window.scale_factor().unwrap_or(1.0);
    let width = size.width as f64 / scale;
    let height = size.height as f64 / scale;
    (width, (height - STRIP_HEIGHT).max(1.0))
}

fn build_view(app: &AppHandle) -> Result<tauri::Webview, String> {
    let window = app
        .get_window("main")
        .ok_or_else(|| "The player window is not open.".to_string())?;
    let (width, height) = bounds_for(&window);
    let data_dir = paths::ensure_data_dir().join("youtube-view");
    let test_run = guard::is_test_run();
    // B2: the main view has already read the variable; this view must not take
    // arguments from the environment. A later process of the same test run
    // still needs it, so put it back as soon as the view exists.
    let restore = if test_run {
        let saved = std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
        std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
        Some(RestoreEnv(saved))
    } else {
        None
    };
    let app_for_nav = app.clone();
    let app_for_new = app.clone();
    let app_for_load = app.clone();
    let app_for_perm = app.clone();
    let app_for_download = app.clone();
    let mut builder = WebviewBuilder::new(LABEL, WebviewUrl::External(HOME.parse().unwrap()))
        .data_directory(data_dir)
        .on_navigation(move |url| {
            match decision(url) {
                NavDecision::Allowed => true,
                NavDecision::Browser => {
                    // H2: nothing opens without a click in the player.
                    request_outside(&app_for_nav, url);
                    false
                }
                NavDecision::Drop => {
                    let host = url.host_str().unwrap_or("unknown");
                    notice(&app_for_nav, "dropped", &format!("Blocked a link to {host}."), "navigation rule");
                    false
                }
            }
        })
        .on_new_window(move |url, _features| {
            match decision(&url) {
                NavDecision::Allowed => {
                    let app = app_for_new.clone();
                    let target = url.clone();
                    std::thread::spawn(move || {
                        if let Some(view) = app.get_webview(LABEL) {
                            let _ = view.navigate(target);
                        }
                    });
                    NewWindowResponse::Deny
                }
                NavDecision::Browser => {
                    request_outside(&app_for_new, &url);
                    NewWindowResponse::Deny
                }
                NavDecision::Drop => {
                    let host = url.host_str().unwrap_or("unknown").to_string();
                    notice(&app_for_new, "dropped", &format!("Blocked a link to {host}."), "new-window rule");
                    NewWindowResponse::Deny
                }
            }
        })
        .on_download(move |_webview, _event| {
            if matches!(_event, DownloadEvent::Requested { .. }) {
                notice(&app_for_download, "dropped", "Downloads are not allowed in the YouTube view.", "download rule");
            }
            false
        })
        .on_permission_request(move |_webview, _kind| {
            notice(&app_for_perm, "dropped", "YouTube asked for a device permission; it was refused.", "device-permission rule");
            PermissionResponse::Deny
        })
        .on_page_load(move |_webview, payload| {
            let mut state = lock_status();
            match payload.event() {
                PageLoadEvent::Started => {
                    state.load_failed = false;
                    // H4: every full load of the main frame restarts the count.
                    state.load_started = Some(Instant::now());
                }
                PageLoadEvent::Finished => {
                    state.load_failed = false;
                    state.load_started = Some(Instant::now());
                    state.url = payload.url().to_string().chars().take(2_000).collect();
                }
            }
            drop(state);
            status_event(&app_for_load);
        });
    if test_run {
        // B2: wry's defaults are replaced, so they come first; then the test
        // arguments; a test run never plays sound (rule 7).
        let mut args = vec![WRY_DEFAULT_ARGS.to_string()];
        if let Ok(extra) = std::env::var("GOOSEPLAYER_TEST_VIEW_ARGS") {
            let extra = extra.trim();
            if !extra.is_empty() {
                args.push(extra.to_string());
            }
        }
        args.push("--mute-audio".to_string());
        paths::log("youtube: test run view options applied (muted)");
        builder = builder.additional_browser_args(&args.join(" "));
    }
    let built = window.add_child(
        builder,
        LogicalPosition::new(0.0, STRIP_HEIGHT),
        LogicalSize::new(width, height),
    );
    drop(restore);
    let view = built.map_err(|error| format!("The YouTube view could not be created: {error}"))?;
    install_accelerator(app, &view);
    install_frame_guard(&view);
    Ok(view)
}

/// A local address that must never be loaded inside the YouTube view, not even
/// in a frame. `on_navigation` sees top-level navigations only; a frame that
/// loaded the app's own page would get `window.__TAURI_INTERNALS__`. The ACL is
/// the second layer: the app declares a command manifest, and a local origin
/// with no capability entry reaches no app command (the `youtube` label has
/// none). This guard is the first layer, and it also closes the trailing-dot
/// and IPv6 spellings of "localhost".
pub fn is_app_local(uri: &str) -> bool {
    let Ok(url) = url::Url::parse(uri) else {
        return false;
    };
    if matches!(url.scheme(), "tauri" | "ipc" | "asset") {
        return true;
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    host == "localhost"
        || host == "127.0.0.1"
        || host == "[::1]"
        || host == "localhost."
        || host == "tauri.localhost."
        || host == "ipc.localhost."
        || host == "asset.localhost."
        || host.ends_with(".localhost")
        || host.ends_with(".localhost.")
}

fn install_frame_guard(view: &tauri::Webview) {
    let result = view.with_webview(|platform| {
        let controller = platform.controller();
        let core = match unsafe { controller.CoreWebView2() } {
            Ok(core) => core,
            Err(error) => {
                paths::log(&format!("youtube: the frame guard could not attach: {error}"));
                return;
            }
        };
        let handler = webview2_com::NavigationStartingEventHandler::create(Box::new(
            move |_sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut uri = windows62::core::PWSTR::null();
                let _ = unsafe { args.Uri(&mut uri) };
                let text = unsafe { uri.to_string() }.unwrap_or_default();
                if is_app_local(&text) {
                    paths::log("youtube: blocked an app-local frame");
                    let _ = unsafe { args.SetCancel(true) };
                }
                Ok(())
            },
        ));
        let mut token = 0i64;
        let _ = unsafe { core.add_FrameNavigationStarting(&handler, &mut token) };
        std::mem::forget(handler);
    });
    if let Err(error) = result {
        paths::log(&format!("youtube: the frame guard could not attach: {error}"));
    }
}

/// wry 0.58.2's own default when `additional_browser_args` is set: Tauri's doc
/// says the value replaces these.
const WRY_DEFAULT_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// Put `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` back after the view exists, so a
/// second player process of the same test run still gets its own port.
struct RestoreEnv(Option<std::ffi::OsString>);

impl Drop for RestoreEnv {
    fn drop(&mut self) {
        if let Some(value) = self.0.take() {
            std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", value);
        }
    }
}


/// K1.4: the view has the keyboard, so WebView2 reports the app's own keys to
/// the host as `AcceleratorKeyPressed`. YouTube's own keys stay untouched.
fn install_accelerator(app: &AppHandle, view: &tauri::Webview) {
    let handle = app.clone();
    let result = view.with_webview(move |platform| {
        let controller = platform.controller();
        let handler = webview2_com::AcceleratorKeyPressedEventHandler::create(Box::new(
            move |_sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut kind_raw = webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_KEY_EVENT_KIND(1);
                let _ = unsafe { args.KeyEventKind(&mut kind_raw) };
                let kind = kind_raw.0;
                if kind != 0 && kind != 2 {
                    return Ok(());
                }
                let mut vk = 0u32;
                let _ = unsafe { args.VirtualKey(&mut vk) };
                let down = |code: i32| unsafe {
                    windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(code) < 0
                };
                let ctrl = down(0x11);
                let shift = down(0x10);
                let alt = down(0x12);
                let chord = match (ctrl, shift, alt, vk) {
                    (true, false, false, 0x4B) => Some("Ctrl+K"),
                    (true, true, false, 0x4D) => Some("Ctrl+Shift+M"),
                    (true, false, false, 0x59) => Some("Ctrl+Y"),
                    _ => None,
                };
                if let Some(chord) = chord {
                    let _ = handle.emit_to("main", "goose:youtube-key", chord);
                    let _ = unsafe { args.SetHandled(true) };
                    return Ok(());
                }
                if alt && vk == 0x25 {
                    let _ = handle.emit_to("main", "goose:youtube-history", "back");
                    let _ = unsafe { args.SetHandled(true) };
                } else if alt && vk == 0x27 {
                    let _ = handle.emit_to("main", "goose:youtube-history", "forward");
                    let _ = unsafe { args.SetHandled(true) };
                }
                Ok(())
            },
        ));
        let mut token = 0i64;
        let _ = unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) };
        // The event handler must outlive this call; WebView2 keeps its own
        // reference, but the wrapper is a COM object owned here.
        std::mem::forget(handler);
    });
    if let Err(error) = result {
        paths::log(&format!("youtube: the app keys could not be attached: {error}"));
    }
}

/// Async: on Windows `add_child` deadlocks in a synchronous command.
#[tauri::command]
pub async fn youtube_open(app: AppHandle, url: Option<String>) -> Result<(), String> {
    let existing = app.get_webview(LABEL);
    let view = match existing {
        Some(view) => view,
        None => build_view(&app)?,
    };
    if let Some(target) = url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = Url::parse(target).map_err(|_| "That is not a link.".to_string())?;
        match decision(&parsed) {
            NavDecision::Allowed => {
                view.navigate(parsed).map_err(|e| e.to_string())?;
            }
            NavDecision::Browser => {
                request_outside(&app, &parsed);
            }
            NavDecision::Drop => {
                return Err("That link may not open in the YouTube view.".into());
            }
        }
    }
    view.show().map_err(|e| e.to_string())?;
    {
        let mut state = lock_status();
        state.open = true;
        state.visible = true;
    }
    status_event(&app);
    Ok(())
}

/// H2: the button in the player's page. The page sends the address its message
/// shows; the address is only compared with the one the view asked for and
/// kept in Rust, never trusted on its own. The button opens only when both are
/// the same and takes the address once, so a second press opens nothing, and a
/// press on a message that a newer request has replaced opens nothing either
/// (`Ok(None)`, nothing logged as opened). In a test run the Windows call is
/// skipped and the log records the held-back address.
#[tauri::command]
pub fn youtube_open_waiting(address: String) -> Result<Option<String>, String> {
    let Some(address) = take_waiting_outside_for(&address) else {
        return Ok(None);
    };
    if guard::open_https_in_browser(&address) {
        Ok(Some(address))
    } else {
        Err("That address could not be opened in the browser.".into())
    }
}

#[tauri::command]
pub fn youtube_close(app: AppHandle) -> Result<(), String> {
    if let Some(view) = app.get_webview(LABEL) {
        let _ = view.eval(PAUSE_SCRIPT);
        let _ = view.hide();
    }
    {
        let mut state = lock_status();
        state.open = false;
        state.visible = false;
        state.playing = false;
    }
    status_event(&app);
    Ok(())
}

/// Overlay rule: the player's page cannot draw over a native view, so the
/// view hides while a palette, drawer, settings panel or message sheet is
/// open and shows again when it closes. The page video keeps playing.
#[tauri::command]
pub fn youtube_visible(app: AppHandle, visible: bool) -> Result<(), String> {
    if let Some(view) = app.get_webview(LABEL) {
        if visible {
            view.show().map_err(|e| e.to_string())?;
        } else {
            view.hide().map_err(|e| e.to_string())?;
        }
    }
    lock_status().visible = visible;
    status_event(&app);
    Ok(())
}

#[tauri::command]
pub fn youtube_bounds(app: AppHandle, x: f64, y: f64, width: f64, height: f64) -> Result<(), String> {
    if let Some(view) = app.get_webview(LABEL) {
        let _ = view.set_position(LogicalPosition::new(x.max(0.0), y.max(0.0)));
        let _ = view.set_size(LogicalSize::new(width.max(1.0), height.max(1.0)));
    }
    Ok(())
}

#[tauri::command]
pub fn youtube_navigate(app: AppHandle, url: String) -> Result<(), String> {
    let parsed = Url::parse(url.trim()).map_err(|_| "That is not a link.".to_string())?;
    if decision(&parsed) != NavDecision::Allowed {
        return Err("That link may not open in the YouTube view.".into());
    }
    if let Some(view) = app.get_webview(LABEL) {
        view.navigate(parsed).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn youtube_history(app: AppHandle, direction: String) -> Result<(), String> {
    let script = match direction.as_str() {
        "back" => "history.back(); true",
        "forward" => "history.forward(); true",
        "reload" => "location.reload(); true",
        _ => return Err("Unknown history move.".into()),
    };
    if let Some(view) = app.get_webview(LABEL) {
        view.eval(script).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn youtube_mini(app: AppHandle, on: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || youtube_mini_wait(&app, on))
        .await
        .map_err(|e| e.to_string())?
}

/// B1: never wait for a web view's answer on the main thread. The command is
/// async, so this wait runs on a worker thread while WebView2 delivers the
/// answer on the main thread.
fn youtube_mini_wait(app: &AppHandle, on: bool) -> Result<bool, String> {
    let Some(view) = app.get_webview(LABEL) else {
        return Ok(false);
    };
    let script = if on { MINI_SCRIPT } else { UNMINI_SCRIPT };
    let (tx, rx) = std::sync::mpsc::channel();
    view.eval_with_callback(script, move |result| {
        let _ = tx.send(result);
    })
    .map_err(|e| e.to_string())?;
    let applied = rx
        .recv_timeout(Duration::from_secs(2))
        .map(|text| text.trim() == "true")
        .unwrap_or(false);
    Ok(applied)
}

#[tauri::command]
pub fn youtube_status() -> YoutubeStatus {
    lock_status().clone()
}

/// K1.7: a top-level Chromium error page counts as a failed load at once; a
/// page that stays without a title for 15 s counts too. A normal page with a
/// title never counts, however long it stays open.
pub fn load_failed(url: &str, title: &str, elapsed: Option<Duration>) -> bool {
    if url.starts_with("chrome-error:") {
        return true;
    }
    title.is_empty() && elapsed.map(|e| e > Duration::from_secs(15)).unwrap_or(false)
}

/// Poll the view for one-sound, the media box and load failures.
pub fn start(app: AppHandle) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let mut last_page_playing: Option<bool> = None;
        let mut last_mpv_paused: Option<bool> = None;
        let mut last_fullscreen: Option<bool> = None;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some(view) = app.get_webview(LABEL) else {
                continue;
            };
            if !lock_status().open {
                continue;
            }
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            if view
                .eval_with_callback(PROBE_SCRIPT, move |result| {
                    let _ = tx.send(result);
                })
                .is_err()
            {
                continue;
            }
            let Ok(text) = rx.recv_timeout(Duration::from_secs(2)) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            let url = value.get("href").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let title = value
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(300)
                .collect::<String>();
            let page_playing = value
                .get("paused")
                .and_then(|v| v.as_bool())
                .map(|paused| !paused);
            let time = value.get("time").and_then(|v| v.as_f64());
            let fullscreen = value.get("fullscreen").and_then(|v| v.as_bool()).unwrap_or(false);
            if last_fullscreen != Some(fullscreen) {
                last_fullscreen = Some(fullscreen);
                let _ = app.emit_to("main", "goose:youtube-fullscreen", fullscreen);
            }
            // H4: the 15 s count starts at each load of the main frame, not at
            // the first open. `on_page_load` sets it; a view built before its
            // first load starts here.
            let elapsed = {
                let mut state = lock_status();
                if state.load_started.is_none() {
                    state.load_started = Some(Instant::now());
                }
                state.load_started.map(|started| started.elapsed())
            };
            let failed_now = load_failed(&url, &title, elapsed);
            {
                let mut state = lock_status();
                // CR-N2: the status event's address is capped like the title.
                state.url = url.chars().take(2_000).collect();
                state.title = title;
                state.time = time;
                state.fullscreen = fullscreen;
                state.playing = page_playing.unwrap_or(false);
            }

            // K1.7: a view that started loading and never finished gets a
            // plain message instead of a blank page. A top-level Chromium
            // error page (`chrome-error://chromewebdata/`) is already a
            // failed load even though it carries a title such as the host
            // name; on a cold profile that page would otherwise hide the
            // app's own message forever.
            if failed_now {
                let mut state = lock_status();
                if !state.load_failed {
                    state.load_failed = true;
                    drop(state);
                    notice(&app, "offline", "YouTube did not load. Check the connection and try again.", "page did not load");
                }
            }

            let mpv_paused = app
                .mpv()
                .get_property("pause".to_string(), "flag".to_string(), "main")
                .ok()
                .and_then(|value| value.as_bool());
            if let Some(page_now) = page_playing {
                if page_now && last_page_playing == Some(false) {
                    // YouTube started: pause the engine.
                    let _ = crate::engine::submit("set", vec!["pause".into(), "yes".into()]);
                }
            }
            if let (Some(mpv_now), Some(page_now)) = (mpv_paused, page_playing) {
                if page_now && last_mpv_paused == Some(true) && mpv_now == false {
                    // The engine started while YouTube was showing: pause the page.
                    let _ = view.eval(PAUSE_SCRIPT);
                }
            }
            last_page_playing = page_playing;
            last_mpv_paused = mpv_paused;
            status_event(&app);
        }
    });
}

/// Fixed script for the proof hooks; never built from page text. No command
/// calls it today (the engine pause goes through `PAUSE_SCRIPT` directly), so
/// without this marker the build reports it as dead code.
#[allow(dead_code)]
pub fn pause_script() -> &'static str {
    PAUSE_SCRIPT
}

/// Run one fixed script inside the view through WebView2's own DevTools call.
/// The script text is chosen here by name; the page never sends script text.
fn eval_in_view(app: &AppHandle, script: &str) -> Result<serde_json::Value, String> {
    let view = app.get_webview(LABEL).ok_or("The YouTube view is not open.".to_string())?;
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let payload = serde_json::json!({
        "expression": script,
        "returnByValue": true,
        "awaitPromise": true,
        "userGesture": false,
    })
    .to_string();
    view.with_webview(move |platform| {
        let tx_error = tx.clone();
        let controller = platform.controller();
        let core = match unsafe { controller.CoreWebView2() } {
            Ok(core) => core,
            Err(error) => {
                let _ = tx.send(Err(format!("No WebView2 core: {error}")));
                return;
            }
        };
        let handler =
            webview2_com::CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |error, result| {
                    let answer = if error.is_ok() {
                        Ok(result)
                    } else {
                        Err(format!("{error:?}"))
                    };
                    let _ = tx.send(answer);
                    Ok(())
                },
            ));
        let method = windows62::core::HSTRING::from("Runtime.evaluate");
        let parameters = windows62::core::HSTRING::from(payload);
        if let Err(error) = unsafe { core.CallDevToolsProtocolMethod(&method, &parameters, &handler) } {
            let _ = tx_error.send(Err(format!("Runtime.evaluate refused: {error}")));
        }
    })
    .map_err(|e| e.to_string())?;
    let raw = rx
        .recv_timeout(Duration::from_secs(20))
        .map_err(|_| "The view did not answer in time.".to_string())??;
    let envelope: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("The view's answer could not be read: {e}"))?;
    if let Some(details) = envelope.get("exceptionDetails") {
        return Err(format!("The script raised: {details}"));
    }
    Ok(envelope
        .get("result")
        .and_then(|result| result.get("value"))
        .cloned()
        .unwrap_or(serde_json::Value::Null))
}

const SECURITY_SCRIPT: &str = r#"(async () => {
  const out = { hasTauri: typeof window.__TAURI_INTERNALS__, href: location.href };
  const attempt = async (name, args) => {
    try {
      const answer = await Promise.race([
        window.__TAURI_INTERNALS__.invoke(name, args).then(() => 'allowed').catch((error) => String(error).slice(0, 300)),
        new Promise((resolve) => setTimeout(() => resolve('no answer in 2 s'), 2000)),
      ]);
      return answer;
    } catch (error) { return String(error).slice(0, 300); }
  };
  if (out.hasTauri === 'object') {
    out.bootstrap = await attempt('bootstrap');
    out.settings = await attempt('get_settings');
    out.mpv = await attempt('plugin:libmpv|get_property', { name: 'pause', format: 'flag', windowLabel: 'main' });
  }
  return out;
})()"#;

const NAVIGATE_HTTP_SCRIPT: &str = r#"(async () => {
  const before = location.href;
  location.href = 'http://example.invalid/';
  await new Promise((r) => setTimeout(r, 1500));
  return { before, after: location.href };
})()"#;

const NAVIGATE_APP_SCRIPT: &str = r#"(async () => {
  const before = location.href;
  location.href = 'http://tauri.localhost/';
  await new Promise((r) => setTimeout(r, 1500));
  return { before, after: location.href };
})()"#;

const WINDOW_OPEN_BAD_SCRIPT: &str = r#"(() => {
  const opened = window.open('http://example.invalid/');
  return { opened: !!opened };
})()"#;

const WINDOW_OPEN_YOUTUBE_SCRIPT: &str = r#"(() => {
  const opened = window.open('https://www.youtube.com/watch?v=jNQXAC9IVRw', '_blank');
  return { opened: !!opened };
})()"#;

const PAGE_STATE_SCRIPT: &str = r#"(() => {
  const video = document.querySelector('video');
  return { href: location.href, title: document.title.slice(0, 300), video: !!video, paused: video ? video.paused : null, time: video ? video.currentTime : null };
})()"#;

const PLAY_SCRIPT: &str = r#"(async () => {
  const video = document.querySelector('video');
  if (!video) return { video: false };
  video.muted = true;
  try { await video.play(); } catch (error) { return { video: true, error: String(error).slice(0, 200) }; }
  return { video: true, paused: video.paused, time: video.currentTime };
})()"#;

const STORAGE_WRITE_SCRIPT: &str = r#"(() => {
  localStorage.setItem('gp-phase3-proof', 'still-here');
  return localStorage.getItem('gp-phase3-proof');
})()"#;

const STORAGE_READ_SCRIPT: &str = r#"(() => localStorage.getItem('gp-phase3-proof'))()"#;

/// The first check of both fixed probe commands. Split out so the start hook
/// `--youtube-probe-gate` can prove the refusal in a switch process, where the
/// debugging port is gone and no page can call the command.
pub fn probe_gate() -> bool {
    guard::test_run_only("youtube_probe")
}

#[tauri::command]
pub async fn youtube_probe(app: AppHandle, kind: String) -> Result<serde_json::Value, String> {
    if !probe_gate() {
        return Err("This check runs only in a test data folder.".into());
    }
    let script = match kind.as_str() {
        "security" => SECURITY_SCRIPT,
        "navigate-http" => NAVIGATE_HTTP_SCRIPT,
        "navigate-app" => NAVIGATE_APP_SCRIPT,
        "window-open-bad" => WINDOW_OPEN_BAD_SCRIPT,
        "window-open-youtube" => WINDOW_OPEN_YOUTUBE_SCRIPT,
        "page" => PAGE_STATE_SCRIPT,
        "play" => PLAY_SCRIPT,
        "storage-write" => STORAGE_WRITE_SCRIPT,
        "storage-read" => STORAGE_READ_SCRIPT,
        _ => return Err("Unknown probe.".into()),
    };
    // B1: the wait runs on a worker thread, never on the one that must deliver
    // the answer.
    tauri::async_runtime::spawn_blocking(move || eval_in_view(&app, script))
        .await
        .map_err(|e| e.to_string())?
}

/// Proof hook for the page wiring of the view's app keys. The real capture is
/// `AcceleratorKeyPressed`; this emits the same event it emits.
#[tauri::command]
pub fn youtube_key_probe(app: AppHandle, chord: String) -> Result<(), String> {
    if !guard::test_run_only("youtube_key_probe") {
        return Err("This check runs only in a test data folder.".into());
    }
    if !matches!(chord.as_str(), "Ctrl+K" | "Ctrl+Shift+M" | "Ctrl+Y") {
        return Err("Unknown key.".into());
    }
    let _ = app.emit_to("main", "goose:youtube-key", chord);
    Ok(())
}

#[cfg(test)]
mod tests {    use super::*;

    #[test]
    fn a_chromium_error_page_or_a_timeless_page_is_the_offline_message() {
        assert!(load_failed("chrome-error://chromewebdata/", "www.youtube.com", None));
        assert!(!load_failed("https://www.youtube.com/", "", Some(Duration::from_secs(5))));
        assert!(load_failed("https://www.youtube.com/", "", Some(Duration::from_secs(16))));
        assert!(!load_failed("https://www.youtube.com/", "YouTube", Some(Duration::from_secs(600))));
    }

    #[test]
    fn youtube_and_google_hosts_load_in_the_view() {
        for url in [
            "https://www.youtube.com/",
            "https://m.youtube.com/watch?v=x",
            "https://youtu.be/x",
            "https://accounts.google.com/signin",
            "https://consent.youtube.com/m?continue=x",
        ] {
            assert_eq!(decision(&Url::parse(url).unwrap()), NavDecision::Allowed, "{url}");
        }
    }

    #[test]
    fn outside_https_goes_to_the_browser() {
        for url in [
            "https://example.com/",
            "https://evil-youtube.com/",
            "https://youtube.com.evil.example/",
            "https://g00gle.com/",
            "https://google.com/",
            "https://www.google.com/",
            "https://myaccount.google.com/",
            "https://mail.google.com/",
        ] {
            assert_eq!(decision(&Url::parse(url).unwrap()), NavDecision::Browser, "{url}");
        }
    }

    #[test]
    fn other_schemes_and_app_pages_are_dropped() {
        for url in [
            "http://example.com/",
            "http://www.youtube.com/",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "https://tauri.localhost/",
            "https://ipc.localhost/",
            "https://asset.localhost/",
            "https://localhost/",
            "https://127.0.0.1/",
        ] {
            assert_eq!(decision(&Url::parse(url).unwrap()), NavDecision::Drop, "{url}");
        }
    }

    #[test]
    fn the_mini_scripts_are_fixed_text() {
        assert!(MINI_SCRIPT.contains("#movie_player"));
        assert!(UNMINI_SCRIPT.contains(MINI_STYLE_ID));
        assert!(!PAUSE_SCRIPT.contains("location"));
    }

    /// The one waiting slot is shared by every test here and Rust runs tests on
    /// parallel threads, so each test that fills the slot holds this lock from
    /// its first hold to its last take. Without it one test's hold could
    /// replace another's between its hold and its take.
    static SLOT: Mutex<()> = Mutex::new(());

    fn lock_slot() -> std::sync::MutexGuard<'static, ()> {
        SLOT.lock().unwrap_or_else(|p| p.into_inner())
    }

    #[test]
    fn a_shown_address_is_taken_once_and_only_when_it_matches() {
        let _serial = lock_slot();
        // Start from a known state: whatever another test may have left.
        let _ = take_waiting_outside();
        hold_outside("https://shown.example.invalid/page");
        assert_eq!(
            take_waiting_outside_for("https://shown.example.invalid/page").as_deref(),
            Some("https://shown.example.invalid/page"),
            "the address the message shows is opened"
        );
        assert_eq!(
            take_waiting_outside_for("https://shown.example.invalid/page"),
            None,
            "a second press finds an empty slot"
        );
        assert_eq!(take_waiting_outside(), None, "and nothing else is left");
    }

    #[test]
    fn a_stale_address_opens_nothing_and_leaves_the_newer_request_waiting() {
        let _serial = lock_slot();
        hold_outside("https://newer.example.invalid/two");
        assert_eq!(
            take_waiting_outside_for("https://older.example.invalid/one"),
            None,
            "a click on the replaced message opens nothing"
        );
        assert_eq!(
            take_waiting_outside_for("").as_deref(),
            None,
            "an empty address opens nothing"
        );
        assert_eq!(
            take_waiting_outside_for("https://newer.example.invalid/two").as_deref(),
            Some("https://newer.example.invalid/two"),
            "the newer request was left in the slot for its own click"
        );
        assert_eq!(take_waiting_outside(), None);
    }

    #[test]
    fn a_newer_hold_replaces_the_older_one() {
        let _serial = lock_slot();
        assert_eq!(hold_outside("https://older.example.invalid/one"), "older.example.invalid");
        assert_eq!(hold_outside("https://newer.example.invalid/two"), "newer.example.invalid");
        assert_eq!(
            take_waiting_outside_for("https://older.example.invalid/one"),
            None,
            "the older address is no longer waiting"
        );
        assert_eq!(
            take_waiting_outside_for("https://newer.example.invalid/two").as_deref(),
            Some("https://newer.example.invalid/two"),
            "only the newest request is"
        );
        // Dismissing the message does not need the slot: an empty slot and a
        // mismatching address answer the same.
        assert_eq!(take_waiting_outside_for("https://newer.example.invalid/two"), None);
    }

    #[test]
    fn an_outside_request_replaces_the_old_one_and_is_taken_once() {
        let _serial = lock_slot();
        // Another of these tests may have run first; each leaves the slot
        // empty, so under the lock it is empty here.
        assert_eq!(take_waiting_outside(), None, "each test leaves the slot empty");
        assert_eq!(hold_outside("https://example.invalid/one"), "example.invalid");
        assert_eq!(hold_outside("https://second.invalid/two"), "second.invalid");
        assert_eq!(
            take_waiting_outside().as_deref(),
            Some("https://second.invalid/two"),
            "the newest request replaces the old"
        );
        assert_eq!(take_waiting_outside(), None, "a press takes the address once");
        // The host text is cut at 80 characters, keeping the end that names it.
        let long = format!("https://{}.example.invalid/", "a".repeat(200));
        let host = hold_outside(&long);
        assert_eq!(host.chars().count(), 80);
        assert!(host.starts_with('…'), "the cut is marked");
        assert!(host.ends_with(".example.invalid"), "the end of the host is kept");
        let _ = take_waiting_outside();
    }

    #[test]
    fn app_local_addresses_are_recognised_as_frames() {
        for url in [
            "http://tauri.localhost/",
            "https://tauri.localhost/",
            "http://ipc.localhost/",
            "http://asset.localhost/x",
            "http://127.0.0.1:1420/",
            "http://foo.localhost/",
            "https://tauri.localhost./",
            "http://[::1]/",
            "tauri://localhost/",
        ] {
            assert!(is_app_local(url), "{url}");
        }
        for url in [
            "https://www.youtube.com/",
            "https://accounts.google.com/signin",
            "https://example.com/",
            "about:blank",
            "not a link",
        ] {
            assert!(!is_app_local(url), "{url}");
        }
    }
}
