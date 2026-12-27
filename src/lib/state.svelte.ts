import type { Chapter, LiveStats, PlaylistEntry, Toast, ToastAction } from "./types";

export interface UiState {
  ready: boolean;
  error: string;
  controlsVisible: boolean;
  pinned: boolean;
  dockHovered: boolean;
  popover: "settings" | "subtitles" | "volume" | "chapters" | null;
  dialog: "goTo" | "openUrl" | "shortcuts" | "playlist" | "palette" | "history" | "queue" | "sleep" | "export" | "folders" | "library" | null;
  /** The folder the folder browser opens with; null is the drive list. */
  folderStart: string | null;
  drawer: boolean;
  mini: boolean;
  fullscreen: boolean;
  maximized: boolean;
  theme: "dark" | "light";
  toasts: Toast[];
  /** Links on their way, oldest first; the window shows the newest in words. */
  linkWork: { id: number; text: string }[];
  playlist: PlaylistEntry[];
  playlistTitle: string;
  captureAction: string | null;
  dropActive: boolean;
  countdown: { name: string; seconds: number; target: number } | null;
  /** H2: one outside link the YouTube view asked for, waiting for a click. */
  outside: { host: string; url: string } | null;
  settingsSection: string;
  chapters: Chapter[];
  showStats: boolean;
  /** F-1: a find request that arrived before the finder mounted. */
  findSubtitlesPending: boolean;
}

export const ui = $state<UiState>({
  ready: false,
  error: "",
  controlsVisible: true,
  pinned: false,
  dockHovered: false,
  popover: null,
  dialog: null,
  folderStart: null,
  drawer: false,
  mini: false,
  fullscreen: false,
  maximized: false,
  theme: "dark",
  toasts: [],
  linkWork: [],
  playlist: [],
  playlistTitle: "",
  captureAction: null,
  dropActive: false,
  countdown: null,
  outside: null,
  settingsSection: "playback",
  chapters: [],
  showStats: false,
  findSubtitlesPending: false,
});

let toastCounter = 0;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export function notify(
  text: string,
  options: { detail?: string; tone?: Toast["tone"]; action?: ToastAction; ms?: number | null } = {},
): number {
  const id = ++toastCounter;
  const toast: Toast = {
    id,
    text,
    detail: options.detail,
    tone: options.tone ?? "info",
    action: options.action,
  };
  ui.toasts = [...ui.toasts.slice(-2), toast];
  if (options.ms !== null) {
    const ms = options.ms ?? (options.action ? 6500 : 2800);
    timers.set(id, setTimeout(() => dismissToast(id), ms));
  }
  return id;
}

export function dismissToast(id: number) {
  const timer = timers.get(id);
  if (timer) clearTimeout(timer);
  timers.delete(id);
  ui.toasts = ui.toasts.filter((toast) => toast.id !== id);
}

/** Shows that a link is on its way, until `endLinkWork` gets the same number. */
export function beginLinkWork(text = "Opening the link…"): number {
  const id = ++toastCounter;
  ui.linkWork = [...ui.linkWork, { id, text }];
  return id;
}

export function setLinkWork(id: number, text: string) {
  ui.linkWork = ui.linkWork.map((work) => (work.id === id ? { id, text } : work));
}

export function endLinkWork(id: number) {
  ui.linkWork = ui.linkWork.filter((work) => work.id !== id);
}

export const RESUME_TOAST_MS = 3000;
export const RESUME_TOAST_PREFIX = "Resumed at ";

/** The resume notice and its "Start over" action, with one shared duration. */
export function notifyResumed(at: string, startOver: () => void): number {
  return notify(`${RESUME_TOAST_PREFIX}${at}`, {
    action: { label: "Start over", run: startOver },
    ms: RESUME_TOAST_MS,
  });
}

/**
 * A "Resumed at ..." toast belongs to the file that was just playing. Going
 * back to the start screen must not leave it floating over an empty window;
 * other notices (errors, saves, settings) are still relevant and stay.
 */
export function dismissResumedToasts() {
  for (const toast of [...ui.toasts]) {
    if (toast.text.startsWith(RESUME_TOAST_PREFIX)) dismissToast(toast.id);
  }
}

export function openPopover(which: UiState["popover"], settingsSection = "playback") {
  ui.popover = which;
  ui.settingsSection = settingsSection;
  ui.dialog = null;
  if (which) ui.drawer = false;
}

export function closePopover() {
  ui.popover = null;
}

export function openDialog(which: UiState["dialog"]) {
  ui.popover = null;
  ui.drawer = false;
  ui.dialog = which;
}

export function closeDialog() {
  ui.dialog = null;
  ui.captureAction = null;
}

export function toggleDrawer(open?: boolean) {
  ui.drawer = open ?? !ui.drawer;
  if (ui.drawer) {
    ui.popover = null;
    ui.dialog = null;
  }
}

export function closeOverlays() {
  ui.popover = null;
  ui.dialog = null;
  ui.drawer = false;
  ui.captureAction = null;
}
