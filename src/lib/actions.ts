import { player } from "./player.svelte";
import { openDialog, openPopover, toggleDrawer, ui } from "./state.svelte";

/** Keys that may auto-repeat while held (seeking, volume, speed, frames). */
const REPEATABLE = new Set([
  "seek-back-10",
  "seek-forward-10",
  "seek-back-5",
  "seek-forward-5",
  "seek-back-1",
  "seek-forward-1",
  "volume-up",
  "volume-down",
  "speed-down",
  "speed-up",
  "frame-back",
  "frame-forward",
  "chapter-prev",
  "chapter-next",
]);

export function isRepeatableAction(action: string): boolean {
  return REPEATABLE.has(action);
}

export function runAction(action: string, chord: string): boolean {
  if (action.startsWith("seek-percent-")) {
    const digit = Number.parseInt(action.slice("seek-percent-".length), 10);
    if (Number.isFinite(digit)) void player.seekPercent(digit * 10);
    return true;
  }
  switch (action) {
    case "play-pause":
      void player.togglePlay();
      return true;
    case "seek-back-10":
      void player.seekBy(-10);
      return true;
    case "seek-forward-10":
      void player.seekBy(10);
      return true;
    case "seek-back-5":
      void player.seekBy(-5);
      return true;
    case "seek-forward-5":
      void player.seekBy(5);
      return true;
    case "seek-back-1":
      void player.seekBy(-1);
      return true;
    case "seek-forward-1":
      void player.seekBy(1);
      return true;
    case "volume-up":
      void player.changeVolume(5);
      return true;
    case "volume-down":
      void player.changeVolume(-5);
      return true;
    case "mute":
      void player.toggleMute();
      return true;
    case "speed-down":
      void player.changeSpeed(-0.25);
      return true;
    case "speed-up":
      void player.changeSpeed(0.25);
      return true;
    case "frame-back":
      void player.frameStep(-1);
      return true;
    case "frame-forward":
      void player.frameStep(1);
      return true;
    case "chapter-prev":
      void player.prevChapter();
      return true;
    case "chapter-next":
      void player.nextChapter();
      return true;
    case "export-clip":
      openDialog("export");
      return true;
    case "ocr-picture":
      void player.openOcr();
      return true;
    case "find-subtitles":
      ui.findSubtitlesPending = true;
      toggleDrawer(true);
      window.dispatchEvent(new CustomEvent("gp:find-subtitles"));
      return true;
    case "skip-chapter":
      void player.skipChapter();
      return true;
    case "file-prev":
      void player.prevFile();
      return true;
    case "file-next":
      void player.nextFile();
      return true;
    case "fullscreen":
      void player.toggleFullscreen();
      return true;
    case "stats":
      player.toggleStats();
      return true;
    case "subtitles":
      void player.toggleSubtitles();
      return true;
    case "help":
      openDialog("shortcuts");
      return true;
    case "command-palette":
      openDialog("palette");
      return true;
    case "youtube":
      void player.toggleYoutube();
      return true;
    case "quick-settings":
      toggleDrawer();
      return true;
    case "settings-full":
      // P6.3: the full Settings page, from wherever the player is.
      openPopover("settings");
      return true;
    case "queue-panel":
      openDialog("queue");
      return true;
    case "history-panel":
      openDialog("history");
      return true;
    case "mini-player":
      void player.toggleMiniPlayer();
      return true;
    case "sleep-timer":
      openDialog("sleep");
      return true;
    case "open-file":
      void player.openFileDialog();
      return true;
    case "open-url":
      openDialog("openUrl");
      return true;
    case "go-to-time":
      openDialog("goTo");
      return true;
    case "screenshot":
      void player.takeScreenshot("file");
      return true;
    case "screenshot-copy":
      void player.takeScreenshot("clipboard");
      return true;
    case "ab-a":
      void player.setABStart();
      return true;
    case "ab-b":
      void player.setABEnd();
      return true;
    case "ab-clear":
      void player.clearAB();
      return true;
    case "repeat-cycle":
      void player.cycleRepeat();
      return true;
    case "sub-delay-down":
      void player.adjustSubtitleDelay(-0.1);
      return true;
    case "sub-delay-up":
      void player.adjustSubtitleDelay(0.1);
      return true;
    case "sub-delay-reset":
      void player.setSubtitleDelay(0);
      return true;
    case "audio-delay-down":
      void player.adjustAudioDelay(-0.05);
      return true;
    case "audio-delay-up":
      void player.adjustAudioDelay(0.05);
      return true;
    case "audio-delay-reset":
      void player.setAudioDelay(0);
      return true;
    case "window-50":
      void player.resizeWindow(50);
      return true;
    case "window-100":
      void player.resizeWindow(100);
      return true;
    case "window-200":
      void player.resizeWindow(200);
      return true;
    case "hold-2x":
      // Handled by keydown/keyup in App.
      return true;
    default:
      return false;
  }
}
