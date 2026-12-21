import { invoke } from "@tauri-apps/api/core";
import type {
  Bootstrap,
  LinkResolution,
  LiveStats,
  OpenPlan,
  Settings,
  ShotResult,
  WindowInfo,
} from "./types";

export interface OsStatus {
  keySet: boolean;
  userName: string | null;
  lastTest: string | null;
  loggedIn: boolean;
}

/// G3: one row of the folder browser.
export interface BrowseEntry {
  name: string;
  path: string;
  kind: "folder" | "media" | "playlist";
  size: number;
  modified: number;
}

/// G3.6: one place in the side list.
export interface Place {
  kind: "drive" | "share" | "server" | "library";
  label: string;
  path: string;
}

/// G3.2: one folder's answer.
export interface BrowseListing {
  path: string;
  parent: string | null;
  entries: BrowseEntry[];
  more: number;
  drives: boolean;
  places: Place[];
}

/// J2.5: one row of a media server's answer.
export interface DlnaRow {
  id: string;
  title: string;
  container: boolean;
  url: string | null;
  reason: string;
  size: number;
  mime: string;
}

export interface DlnaListing {
  rows: DlnaRow[];
  total: number;
  start: number;
}

/// G4.2: one row of the video library.
export interface LibraryRow {
  id: number;
  path: string;
  title: string;
  kind: string;
  year: number | null;
  tmdbId: number | null;
  poster: string;
  size: number;
  fileTime: number;
  added: number;
  /** Watched status from play history (played to the last 5%). */
  watched: boolean;
  /** Fraction watched, 0..=1; 0 when never played. */
  progress: number;
}

export interface LibraryPage {
  rows: LibraryRow[];
  total: number;
}

/// G4.5: one TMDB answer.
export interface TmdbMatch {
  id: number;
  title: string;
  year: number | null;
  posterPath: string | null;
}

export interface ScanSummary {
  scanned: number;
  matched: number;
  posters: number;
  removed: number;
  message: string;
}

/// H7.3: what a check found.
export interface UpdateInfo {
  version: string;
  date: string;
  size: number;
  notes: string;
}

export interface OsRow {
  fileId: number;
  language: string;
  release: string;
  hearingImpaired: boolean;
  downloads: number;
  hashMatch: boolean;
}

export interface OcrLine {
  text: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface OcrText {
  text: string;
  lines: OcrLine[];
  width: number;
  height: number;
}

export interface OcrLanguage {
  tag: string;
  name: string;
}

export interface PictureSubsStatus {
  running: boolean;
  progress: number;
  message: string;
  output: string | null;
}

export const api = {  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  rebindShortcut: (action: string, chord: string) =>
    invoke<Settings>("rebind_shortcut", { action, chord }),
  resetShortcuts: () => invoke<Settings>("reset_shortcuts"),
  planOpen: (path: string) => invoke<OpenPlan>("plan_open", { path }),
  planPaths: (paths: string[]) => invoke<OpenPlan>("plan_paths", { paths }),
  browsePlaces: () => invoke<Place[]>("browse_places"),
  browseList: (path: string | null) => invoke<BrowseListing>("browse_list", { path }),
  browseRecent: () => invoke<string[]>("browse_recent"),
  addShare: (name: string, path: string) => invoke<Place[]>("add_share", { name, path }),
  removeShare: (path: string) => invoke<Place[]>("remove_share", { path }),
  addServer: (name: string, description: string) =>
    invoke<Place[]>("add_server", { name, description }),
  removeServer: (description: string) => invoke<Place[]>("remove_server", { description }),
  dlnaDiscover: () =>
    invoke<{ name: string; description: string }[]>("dlna_discover"),
  dlnaBrowse: (description: string, objectId: string, start: number | null) =>
    invoke<DlnaListing>("dlna_browse", { description, objectId, start }),
  librarySources: () => invoke<string[]>("library_sources"),
  libraryOpenScanDue: () => invoke<boolean>("library_open_scan_due"),
  libraryAddSource: () => invoke<string[]>("library_add_source"),
  libraryRemoveSource: (path: string) => invoke<string[]>("library_remove_source", { path }),
  libraryScan: () => invoke<ScanSummary>("library_scan"),
  libraryList: (query: string, sort: string, limit: number, offset: number) =>
    invoke<LibraryPage>("library_list", { query, sort, limit, offset }),
  libraryPoster: (id: number) => invoke<string | null>("library_poster", { id }),
  libraryFindMatch: (title: string, year: number | null, kind: string) =>
    invoke<TmdbMatch[]>("library_find_match", { title, year, kind }),
  librarySetMatch: (id: number, tmdbId: number, posterPath: string | null, title: string | null, year: number | null) =>
    invoke<void>("library_set_match_choice", { id, tmdbId, posterPath, title, year }),
  tmdbStatus: () => invoke<{ keySet: boolean }>("tmdb_status"),
  tmdbSave: (key: string) => invoke<{ keySet: boolean }>("tmdb_save", { key }),
  tmdbRemove: () => invoke<{ keySet: boolean }>("tmdb_remove"),
  tmdbTest: () => invoke<{ message: string }>("tmdb_test"),
  updateStatus: () => invoke<{ setUp: boolean; endpointIsHttps: boolean }>("update_status"),
  updateCheck: (automatic: boolean) =>
    invoke<UpdateInfo | null>("update_check", { automatic }),
  updateDownload: () => invoke<string>("update_download"),
  updateInstall: () => invoke<void>("update_install"),
  getResume: (path: string, enabled: boolean) =>
    invoke<number | null>("get_resume", { path, enabled }),
  saveResume: (path: string, position: number, duration: number, session?: number) =>
    invoke<void>(
      "save_resume",
      session == null ? { path, position, duration } : { path, position, duration, session },
    ),
  clearResume: (path: string, session?: number) =>
    invoke<void>("clear_resume", session == null ? { path } : { path, session }),
  flushResume: () => invoke<void>("flush_resume"),
  closeFile: () => invoke<void>("close_file"),
  resolveLink: (url: string) => invoke<LinkResolution>("resolve_link", { url }),
  startEngine: () => invoke<void>("start_engine"),
  takeScreenshot: (mode: "file" | "clipboard", includeSubs: boolean, stamp: string) =>
    invoke<ShotResult>("take_screenshot", { mode, includeSubs, stamp }),
  ocrLanguages: () => invoke<OcrLanguage[]>("ocr_languages"),
  ocrPicture: (language: string | null) => invoke<OcrText>("ocr_picture", { language }),
  copyOcrText: (text: string) => invoke<string>("copy_ocr_text", { text }),
  ocrLastCopy: () => invoke<string>("ocr_last_copy"),
  pictureSubsConvert: (sid: number, label: string, lang: string) =>
    invoke<{ path: string; pictures: number; written: number; empty: number; lines: number; characters: number; message: string }>(
      "picture_subs_convert",
      { sid, label, lang },
    ),
  pictureSubsStatus: () => invoke<PictureSubsStatus>("picture_subs_status"),
  pictureSubsCancel: () => invoke<PictureSubsStatus>("picture_subs_cancel"),
  saveWindowState: () => invoke<void>("save_window_state"),
  fitWindowToVideo: () => invoke<WindowInfo>("fit_window_to_video"),
  resizeWindow: (percent: number) => invoke<WindowInfo>("resize_window", { percent }),
  setAlwaysOnTop: (on: boolean) => invoke<void>("set_always_on_top", { on }),
  osStatus: () => invoke<OsStatus>("os_status"),
  osSave: (key: string, userName: string, password: string) =>
    invoke<OsStatus>("os_save", { key, userName, password }),
  osRemove: () => invoke<OsStatus>("os_remove"),
  osTest: () => invoke<{ message: string }>("os_test"),
  osSearch: (title: string | null, languages: string[]) =>
    invoke<{ rows: OsRow[]; message: string }>("os_search", { title, languages }),
  osDownload: (fileId: number, language: string) =>
    invoke<{ path: string; remaining: number | null; resetTimeUtc: string; message: string }>(
      "os_download",
      { fileId, language },
    ),
  exportClip: (options: { start: number; end: number; format: string; height: string; sound: boolean; gifWidth: number | null; gifFps: number | null }) =>
    invoke<{ path: string; bytes: number; format: string; message: string }>("export_clip", options),
  exportStatus: () =>
    invoke<{ running: boolean; progress: number; output: string | null; message: string }>("export_status"),
  exportCancel: () =>
    invoke<{ running: boolean; progress: number; output: string | null; message: string }>("export_cancel"),
  fixTiming: () =>
    invoke<{
      matched: boolean;
      changed?: boolean;
      message: string;
      shift?: number;
      ratio?: number;
      beforeDelay?: number;
      beforeSpeed?: number;
    }>("fix_timing"),
  syncStatus: () => invoke<{ running: boolean; progress: number; message: string }>("sync_status"),
  syncCancel: () => invoke<{ running: boolean; progress: number; message: string }>("sync_cancel"),
  syncTempClean: () => invoke<{ left: string[] }>("sync_temp_clean"),
  restoreTiming: (delay: number, speed: number) =>
    invoke<{ cleared: boolean }>("timing_undo", { delay, speed }),
  timingReset: () =>
    invoke<{ delay: number; speed: number }>("timing_reset"),
  timingRestore: () =>
    invoke<{ found: boolean; delay?: number; speed?: number }>("timing_restore"),
  subsForVideo: (video: string) =>
    invoke<{ subtitles: { path: string; language: string }[] }>("subs_for_video", { video }),

  setBorderless: (borderless: boolean) => invoke<void>("set_borderless", { borderless }),
  setAmbientGlow: (strength: string) =>
    invoke<{ strength: string; borderBackground: string; backgroundBlurRadius: string }>(
      "set_ambient_glow",
      { strength },
    ),
  setUpscalePreset: (preset: string) =>
    invoke<{ preset: string; glslShaders: string }>("set_upscale_preset", { preset }),
  quit: () => invoke<void>("quit_app"),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  waitMpv: () => invoke<void>("wait_mpv"),
  openInNewWindow: (path: string) => invoke<void>("open_in_new_window", { path }),
  openExternal: (url: string) => invoke<void>("open_external", { url }),
  shutdownPc: (seconds: number) => invoke<void>("shutdown_pc", { seconds }),
  cancelShutdown: () => invoke<void>("cancel_shutdown"),
  thumbAt: (path: string, seconds: number) => invoke<string>("thumb_at", { path, seconds }),
  thumbCacheInfo: () => invoke<[string, number]>("thumb_cache_info"),
  sleepStart: (endsAt: number, action: string) => invoke<void>("sleep_start", { endsAt, action }),
  sleepCancel: () => invoke<void>("sleep_cancel"),
  youtubeOpen: (url: string | null) => invoke<void>("youtube_open", { url }),
  youtubeOpenWaiting: (address: string) => invoke<string | null>("youtube_open_waiting", { address }),
  youtubeClose: () => invoke<void>("youtube_close"),
  youtubeVisible: (visible: boolean) => invoke<void>("youtube_visible", { visible }),
  youtubeBounds: (x: number, y: number, width: number, height: number) =>
    invoke<void>("youtube_bounds", { x, y, width, height }),
  youtubeNavigate: (url: string) => invoke<void>("youtube_navigate", { url }),
  youtubeHistory: (direction: "back" | "forward" | "reload") =>
    invoke<void>("youtube_history", { direction }),
  youtubeMini: (on: boolean) => invoke<boolean>("youtube_mini", { on }),
  youtubeStatus: () => invoke<YoutubeStatus>("youtube_status"),
  youtubeProbe: (kind: string) => invoke<unknown>("youtube_probe", { kind }),
  ytToolsStatus: () => invoke<YtToolsStatus>("yt_tools_status"),
  ytInstall: () => invoke<YtToolsStatus>("yt_install"),
  ytUpdate: () => invoke<YtUpdateInfo>("yt_update"),
  ytResolve: (url: string, playlist: boolean) =>
    invoke<YtResolution>("yt_resolve", { url, playlist }),
  ytPlay: (job: string, height: number | null, start: number | null, session?: number) =>
    invoke<void>(
      "yt_play",
      session == null ? { job, height, start } : { job, height, start, session },
    ),
  setLinkType: (enabled: boolean) => invoke<boolean>("set_link_type", { enabled }),
  linkTypeStatus: () => invoke<boolean>("link_type_status"),
};

export interface YtToolsStatus {
  installed: boolean;
  ytdlpVersion: string;
  denoVersion: string;
  ytdlpBytes: number;
  denoBytes: number;
  folder: string;
  message: string;
}

export interface YtUpdateInfo {
  installed: string;
  latest: string;
  size: number;
  newer: boolean;
  updated: boolean;
  message: string;
}

export interface YtVideoPreview {
  job: string;
  title: string;
  channel: string;
  duration: number | null;
  chapters: { start: number; title: string }[];
  heights: number[];
  isLive: boolean;
}

export interface YtPlaylistPreview {
  title: string;
  entries: { title: string; url: string }[];
  truncated: boolean;
}

export type YtResolution =
  | { kind: "video"; video: YtVideoPreview }
  | { kind: "playlist"; playlist: YtPlaylistPreview };

export interface YoutubeStatus {
  open: boolean;
  url: string;
  title: string;
  playing: boolean;
  time: number | null;
  loadFailed: boolean;
  fullscreen: boolean;
}

export type StatsPayload = LiveStats;
