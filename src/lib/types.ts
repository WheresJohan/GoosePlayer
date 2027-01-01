export type ThemeMode = "system" | "dark" | "light";
export type ResolvedTheme = "dark" | "light";
export type RepeatMode = "off" | "one" | "all";
export type DockTheme = "minimal" | "classic";
export type AlwaysOnTop = "off" | "always" | "playing";

export interface ToastAction {
  label: string;
  run: () => void;
}

export interface Toast {
  id: number;
  text: string;
  detail?: string;
  tone: "info" | "ok" | "warn";
  action?: ToastAction;
}

export interface PictureState {
  brightness: number;
  contrast: number;
  saturation: number;
  gamma: number;
  aspect: string;
  crop: string;
  rotate: number;
  flipH: boolean;
  flipV: boolean;
  deinterlace: boolean;
  autoCrop: boolean;
}

export interface KeyBinding {
  action: string;
  label: string;
  group: string;
  chords: string[];
  editable: boolean;
}

export interface SubtitleStyle {
  fontFamily: string;
  fontSize: number;
  color: string;
  borderSize: number;
  borderColor: string;
  shadowOffset: number;
  position: number;
  assOverride: boolean;
  bold: boolean;
}

export interface Settings {
  version: number;
  theme: ThemeMode;
  accent: string;
  volume: number;
  muted: boolean;
  speed: number;
  resumeEnabled: boolean;
  autoplayNext: boolean;
  invertTimelineWheel: boolean;
  progressLine: boolean;
  alwaysOnTop: AlwaysOnTop;
  borderless: boolean;
  repeat: RepeatMode;
  screenshotDir: string;
  screenshotIncludeSubs: boolean;
  dockTheme: DockTheme;
  dockPosition: "bottom" | "top";
  dockOpacity: number;
  dockSize: number;
  thumbnailSize: number;
  openInNewWindow: boolean;
  linkTypeEnabled: boolean;
  afterPlayback: "nothing" | "pause" | "close" | "shutdown";
  /** A6: off, or one of three fixed strengths for the border glow. */
  ambientGlow: "off" | "soft" | "medium" | "strong";
  /** F5: mpv's language rules. Off keeps Phase 3's track choice. */
  useLanguageRules: boolean;
  audioLanguages: string[];
  subtitleLanguages: string[];
  subsWithMatchingAudio: "none" | "forced" | "any";
  subsWhenNoMatch: "none" | "default";
  /** C5.3: automatic chapter skipping, all off by default. */
  skipIntro: boolean;
  skipRecap: boolean;
  skipCredits: boolean;
  /** D3: the upscaling and sharpening preset; the page sends the name only. */
  upscalePreset: "off" | "sharpen" | "fsr" | "anime4k";
  subtitleStyle: SubtitleStyle;
  keymap: KeyBinding[];
  /** G3/J2: the owner's shares and media servers, and the library's folders. */
  shares: { name: string; path: string }[];
  mediaServers: { name: string; description: string }[];
  librarySources: string[];
  libraryScanOnOpen: boolean;
  libraryScanStamps: string[];
  /** H7.3: an update check at a start, off by default. */
  checkUpdatesAtStart: boolean;
  lastUpdateCheck: number;
}

export interface Bootstrap {
  settings: Settings;
  args: string[];
  version: string;
  dataDir: string;
  screenshotDir: string;
}

export interface QueueItem {
  path: string;
  name: string;
  duration: number | null;
  /** "yt" means a page link resolved by the link helper when it starts.
   * "library" means a file started or queued from the Library: it plays only
   * while its tracked folder is on the disk that was tracked. "disk:" and a
   * name means a file that plays only from the disk it was queued from. */
  kind?: "yt" | "url" | "file" | "library" | `disk:${string}`;
}

export interface OpenPlan {
  kind: "video" | "audio" | "subtitle" | "playlist" | "url";
  queue: QueueItem[];
  index: number;
  folder: string | null;
}

export interface PlaylistEntry {
  name: string;
  url: string;
}

export type LinkResolution =
  | { kind: "stream"; url: string }
  | { kind: "playlist"; url: string | null; entries: PlaylistEntry[]; skipped: number };

export interface Track {
  id: number;
  type: "video" | "audio" | "sub" | string;
  title: string;
  lang: string;
  codec: string;
  selected: boolean;
  external: boolean;
  externalPath?: string;
  default: boolean;
  image?: boolean;
  albumart?: boolean;
}

export interface Chapter {
  title: string;
  time: number;
}

export interface AudioDevice {
  name: string;
  description: string;
}

export interface LiveStats {
  path: string | null;
  filename: string | null;
  mediaTitle: string | null;
  fileFormat: string | null;
  fileSize: number | null;
  videoCodec: string | null;
  width: number | null;
  height: number | null;
  videoBitrate: number | null;
  audioCodec: string | null;
  audioBitrate: number | null;
  audioChannels: number | null;
  audioSampleRate: number | null;
  containerFps: number | null;
  estimatedFps: number | null;
  displayFps: number | null;
  hwdecCurrent: string | null;
  currentVo: string | null;
  currentGpuContext: string | null;
  videoPrimaries: string | null;
  videoGamma: string | null;
  videoPeak: number | null;
  targetPrimaries: string | null;
  targetGamma: string | null;
  targetPeak: number | null;
  frameDrops: number | null;
  decoderDrops: number | null;
  mistimedDrops: number | null;
  voDelayed: number | null;
  demuxer: string | null;
  duration: number | null;
  timePos: number | null;
  paused: boolean | null;
  eof: boolean | null;
  cropW: number | null;
  cropH: number | null;
  cropX: number | null;
  cropY: number | null;
}

export interface ShotResult {
  path: string | null;
  copied: boolean;
  name: string;
}

export interface WindowInfo {
  width: number;
  height: number;
  maximized: boolean;
  fullscreen: boolean;
}

export const DEFAULT_SETTINGS: Settings = {
  version: 1,
  theme: "system",
  accent: "#f5b45c",
  volume: 100,
  muted: false,
  speed: 1,
  resumeEnabled: true,
  autoplayNext: true,
  invertTimelineWheel: false,
  progressLine: true,
  alwaysOnTop: "off",
  borderless: true,
  repeat: "off",
  screenshotDir: "",
  screenshotIncludeSubs: true,
  dockTheme: "minimal",
  dockPosition: "bottom",
  dockOpacity: 1,
  dockSize: 1,
  thumbnailSize: 160,
  openInNewWindow: false,
  linkTypeEnabled: false,
  afterPlayback: "nothing",
  ambientGlow: "off",
  useLanguageRules: false,
  audioLanguages: [],
  subtitleLanguages: [],
  subsWithMatchingAudio: "forced",
  subsWhenNoMatch: "none",
  skipIntro: false,
  skipRecap: false,
  skipCredits: false,
  upscalePreset: "off",
  subtitleStyle: {
    fontFamily: "Segoe UI",
    fontSize: 52,
    color: "#FFFFFF",
    borderSize: 2.5,
    borderColor: "#000000",
    shadowOffset: 0.5,
    position: 95,
    assOverride: false,
    bold: false,
  },
  keymap: [],
  shares: [],
  mediaServers: [],
  librarySources: [],
  libraryScanOnOpen: true,
  libraryScanStamps: [],
  checkUpdatesAtStart: false,
  lastUpdateCheck: 0,
};

export const MEDIA_EXTENSIONS = [
  "mp4", "m4v", "mkv", "webm", "avi", "mov", "mpg", "mpeg", "mpe", "ts", "m2ts", "mts",
  "wmv", "flv", "ogv", "3gp", "3g2", "vob", "iso", "mxf", "divx", "rm", "rmvb", "asf",
  "mp3", "flac", "wav", "m4a", "aac", "ogg", "oga", "opus", "wma", "alac", "aiff", "aif",
  "ape", "wv", "dsf", "dff", "mp2", "mpa", "mka", "ac3", "dts", "m4b",
];

export const SUBTITLE_EXTENSIONS = ["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "mpl2", "jss"];

export function fileExtension(path: string): string {
  // A literal '#' is legal in a Windows filename, including a subtitle.
  const clean = path.includes("://") ? path.split(/[?#]/, 1)[0] : path;
  const dot = clean.lastIndexOf(".");
  return dot >= 0 ? clean.slice(dot + 1).toLowerCase() : "";
}

export function isSubtitlePath(path: string): boolean {
  return SUBTITLE_EXTENSIONS.includes(fileExtension(path));
}

export function isPlaylistPath(path: string): boolean {
  return ["m3u", "m3u8", "pls", "xspf"].includes(fileExtension(path));
}

export function isStreamUrl(value: string): boolean {
  return /^(https?|rtsp|rtsps|rtmp|rtmps|mms|udp|tcp):\/\//i.test(value.trim());
}
