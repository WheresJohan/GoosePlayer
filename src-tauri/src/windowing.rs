use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.width as i32
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.height as i32
    }
}

pub const MIN_VISIBLE: i32 = 120;
/// The size of a new window in pixels of the page, before the display scaling.
pub const DEFAULT_WIDTH: u32 = 1280;
pub const DEFAULT_HEIGHT: u32 = 720;
/// The smallest normal window (`minWidth`, `minHeight` in tauri.conf.json), in
/// pixels of the page. Only the mini player is smaller.
const MIN_WIDTH: u32 = 640;
const MIN_HEIGHT: u32 = 360;

/// A size of the mini player must never be kept as the size of the window.
pub fn is_mini(width: u32, height: u32, scale: f64) -> bool {
    // One pixel of room: 640 * 1.1 is 704.0000000000001.
    let smaller = |side: u32, min: u32| f64::from(side) + 1.0 < f64::from(min) * scale;
    smaller(width, MIN_WIDTH) || smaller(height, MIN_HEIGHT)
}

pub fn visible_width(a: &Rect, b: &Rect) -> i32 {
    (a.right().min(b.right()) - a.x.max(b.x)).max(0)
}

pub fn visible_height(a: &Rect, b: &Rect) -> i32 {
    (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0)
}

/// At least a corner big enough to grab must be on a monitor.
pub fn is_reachable(rect: &Rect, monitors: &[Rect]) -> bool {
    monitors.iter().any(|monitor| {
        visible_width(rect, monitor) >= MIN_VISIBLE && visible_height(rect, monitor) >= MIN_VISIBLE
    })
}

pub fn centered(width: u32, height: u32, monitor: &Rect) -> WindowState {
    WindowState {
        x: monitor.x + (monitor.width as i32 - width as i32) / 2,
        y: monitor.y + (monitor.height as i32 - height as i32) / 2,
        width,
        height,
        maximized: false,
    }
}

/// A new window: the default size at the scaling of its screen, at most 90
/// percent of the work area (the screen without the taskbar) in each direction,
/// in the middle of that area.
pub fn new_window(work_area: &Rect, scale: f64) -> WindowState {
    let side = |default: u32, room: u32| ((f64::from(default) * scale).round() as u32).min(room * 9 / 10);
    centered(
        side(DEFAULT_WIDTH, work_area.width),
        side(DEFAULT_HEIGHT, work_area.height),
        work_area,
    )
}

/// Restore a saved window, or place a new one on the primary monitor, given
/// by its work area and its scaling.
pub fn restore(saved: &WindowState, monitors: &[Rect], work_area: &Rect, scale: f64) -> WindowState {
    let rect = Rect {
        x: saved.x,
        y: saved.y,
        width: saved.width,
        height: saved.height,
    };
    // Without the scaling: the saved place can be on a screen with another one.
    if is_mini(saved.width, saved.height, 1.0) || !is_reachable(&rect, monitors) {
        return new_window(work_area, scale);
    }
    WindowState {
        x: saved.x,
        y: saved.y,
        width: saved.width,
        height: saved.height,
        maximized: saved.maximized,
    }
}

/// F-6: Tao 0.38 keeps `WS_CAPTION` in its style rebuild even when the window
/// was asked to be undecorated, so the native frame never goes away by itself.
/// This is the exact mask change the app applies after `set_decorations`:
/// borderless clears the caption (a thick frame stays for resizing), decorated
/// puts it back.
pub fn borderless_style(style: u32, borderless: bool) -> u32 {
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    if borderless {
        style & !(WS_CAPTION | WS_SYSMENU)
    } else {
        style | WS_CAPTION | WS_SYSMENU
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn borderless_clears_the_native_caption_and_decorated_restores_it() {
        // The live review's value on a framed window.
        let framed = 0x14CF_0000;
        assert_eq!(borderless_style(framed, true) & 0x00C0_0000, 0);
        assert_eq!(borderless_style(framed, true) & 0x0008_0000, 0, "the system menu goes too");
        let restored = borderless_style(0x14CF_0000 & !0x00C0_0000, false);
        assert_eq!(restored & 0x00C0_0000, 0x00C0_0000);
        assert_eq!(restored & 0x0008_0000, 0x0008_0000);
    }

    #[test]
    fn an_onscreen_window_keeps_its_place() {
        let primary = monitor(0, 0, 1920, 1080);
        let saved = WindowState { x: 100, y: 80, width: 1280, height: 720, maximized: false };
        let restored = restore(&saved, &[primary], &primary, 1.5);
        assert_eq!(restored, saved);
    }

    #[test]
    fn a_window_off_every_monitor_is_recentred() {
        let primary = monitor(0, 0, 1920, 1080);
        let saved = WindowState { x: 9000, y: 9000, width: 1280, height: 720, maximized: false };
        let restored = restore(&saved, &[primary], &monitor(0, 0, 1920, 1032), 1.0);
        assert_eq!(restored, WindowState { x: 320, y: 156, width: 1280, height: 720, maximized: false });
    }

    #[test]
    fn a_tiny_saved_window_falls_back_to_the_default() {
        let primary = monitor(0, 0, 1920, 1080);
        let saved = WindowState { x: 10, y: 10, width: 40, height: 30, maximized: false };
        let restored = restore(&saved, &[primary], &primary, 1.0);
        assert_eq!((restored.width, restored.height), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
    }

    #[test]
    fn the_mini_player_is_told_from_the_smallest_window() {
        assert!(is_mini(420, 236, 1.0));
        assert!(is_mini(630, 354, 1.5));
        for (width, height, scale) in [(640, 360, 1.0), (704, 396, 1.1), (800, 450, 1.25), (960, 540, 1.5)] {
            assert!(!is_mini(width, height, scale), "{width} x {height} at {scale}");
        }
    }

    #[test]
    fn a_saved_mini_size_gives_a_new_window() {
        // Versions up to 0.7.99 saved the mini player as the window.
        let primary = monitor(0, 0, 1920, 1080);
        let saved = WindowState { x: 376, y: 195, width: 420, height: 236, maximized: false };
        assert_eq!(restore(&saved, &[primary], &primary, 1.0), new_window(&primary, 1.0));
    }

    #[test]
    fn a_new_window_fits_every_common_screen() {
        // The screen, its scaling, the 48 page pixels of the taskbar of
        // Windows 11, and the size the window gets.
        for (width, height, scale, expected) in [
            (1920, 1080, 1.0, (1280, 720)),
            (1920, 1080, 1.25, (1600, 900)),
            (1920, 1080, 1.5, (1728, 907)),
            (1366, 768, 1.0, (1229, 648)),
            (3840, 2160, 2.0, (2560, 1440)),
        ] {
            let name = format!("{width} x {height} at {scale}");
            let screen = monitor(0, 0, width, height);
            let taskbar = (48.0 * scale) as u32;
            // With the taskbar at the bottom and at the top.
            for work in [
                monitor(0, 0, width, height - taskbar),
                monitor(0, taskbar as i32, width, height - taskbar),
            ] {
                let new = restore(&WindowState::default(), &[screen], &work, scale);
                assert_eq!((new.width, new.height), expected, "{name}");
                assert!(new.x >= work.x && new.y >= work.y, "{name}: {new:?}");
                assert!(new.x + new.width as i32 <= work.right(), "{name}: {new:?}");
                assert!(new.y + new.height as i32 <= work.bottom(), "{name}: {new:?}");
                assert!(f64::from(new.width) / scale >= 867.0, "{name}: the top bar needs 867");
            }
        }
    }

    #[test]
    fn a_second_monitor_counts() {
        let primary = monitor(0, 0, 1920, 1080);
        let side = monitor(-2560, 0, 2560, 1440);
        let saved = WindowState { x: -2000, y: 200, width: 1280, height: 720, maximized: false };
        assert_eq!(restore(&saved, &[primary, side], &primary, 1.0).x, -2000);
    }
}
