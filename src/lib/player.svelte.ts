import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalSize } from "@tauri-apps/api/dpi";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, type OcrLanguage, type OcrLine, type PictureSubsStatus, type YtPlaylistPreview, type YtVideoPreview } from "./api";
import type { YoutubeStatus } from "./api";
import {
  getProp,
  loadMedia,
  mpv,
  onMpvEvent,
  setProp,
} from "./engine";
import {
  clamp,
  dirName,
  fileStamp,
  formatPlaylistChannels,
  formatDelay,
  formatEntries,
  formatTime,
  baseName,
  restoreTarget,
} from "./format";
import {
  aspectCrop,
  aspectName,
  BBOX_FILTER,
  bboxRect,
  cropForNewFile,
  cropToVideoCrop,
  isUsefulCrop,
  type BboxSample,
} from "./crop";
import {
  insertQueueItem,
  isYouTubeWatchUrl,
  nextIndex,
  nextRepeat,
  nextUntriedIndex,
  prevIndex,
} from "./queue";
import {
  autoSkipEnabled,
  chapterEndTime,
  chapterKind,
  kindWord,
  skipLabel,
  upcomingSkipChapter,
  SKIP_LEAD_SECONDS,
  type ChapterKind,
} from "./chapters";
import { isPictureSubtitle, subtitleProperties, subtitleTrackToRestore } from "./subtitles";
import { rememberSubtitle, savedSubtitleLang, subtitleChoice, subtitleKey } from "./subtitleMemory";
import { isLocalMediaPath } from "./timing";
import { playbackErrorMessage, updateHintFor } from "./errors";
import { historyApi, type HistoryEntry, type QueueAdd } from "./history";
import { queueStore, type QueueStoreEntry } from "./queueStore";
import { idleState, type AfterPlaybackAction, type SleepTimerState } from "./sleepTimer";
import {
  ui,
  notify,
  notifyResumed,
  dismissResumedToasts,
  beginLinkWork,
  setLinkWork,
  endLinkWork,
} from "./state.svelte";
import { checkForUpdates } from "./updater.svelte";
import { applyTheme } from "./theme";
import {
  DEFAULT_SETTINGS,
  MEDIA_EXTENSIONS,
  SUBTITLE_EXTENSIONS,
  isPlaylistPath,
  isStreamUrl,
  isSubtitlePath,
  type AudioDevice,
  type Chapter,
  type LiveStats,
  type OpenPlan,
  type PictureState,
  type QueueItem,
  type RepeatMode,
  type Settings,
  type SubtitleStyle,
  type Track,
} from "./types";

type MpvEventShape = {
  playlist_entry_id?: number;
  event?: string;
  name?: string;
  data?: unknown;
  reason?: string;
};

const MEDIA_URL_EXTENSION =
  /\.(mp4|m4v|mkv|webm|avi|mov|ts|m2ts|mp3|m4a|aac|flac|ogg|opus|wav|m3u|m3u8|mpd|pls|xspf)$/i;

/** Phase 1's direct addresses keep their path; a page link goes to the helper. */
export function isDirectLink(text: string): boolean {
  try {
    const url = new URL(text);
    if (url.protocol !== "http:" && url.protocol !== "https:") return true;
    if (["127.0.0.1", "localhost", "[::1]"].includes(url.hostname)) return true;
    return MEDIA_URL_EXTENSION.test(url.pathname);
  } catch {
    return true;
  }
}

function hostOf(text: string): string {
  try {
    return new URL(text).host.toLowerCase();
  } catch {
    return "";
  }
}

function playlistIdOf(text: string): string | null {
  try {
    const list = new URL(text).searchParams.get("list");
    return list && list.length <= 120 ? list : null;
  } catch {
    return null;
  }
}

class Player {
  settings = $state<Settings>(structuredClone(DEFAULT_SETTINGS));
  hasFile = $state(false);
  path = $state("");
  name = $state("");
  title = $state("");
  paused = $state(true);
  loading = $state(false);
  ended = $state(false);
  position = $state(0);
  duration = $state(0);
  /** J3.2: a live stream has no duration; the timeline says "Live" and
   * nothing is stored for resume. */
  live = $state(false);
  volume = $state(100);
  muted = $state(false);
  speed = $state(1);
  chapters = $state<Chapter[]>([]);
  chapter = $state(-1);
  /** C5.2: the chapter button's offer, or null when the chapter is ordinary. */
  chapterSkip = $state<{ index: number; kind: ChapterKind; label: string; auto: boolean; upcoming?: boolean } | null>(null);
  private skippedChapter = -1;
  private manualChapterSeek = -1;
  /** Chapters whose automatic skip was announced early, and ones the owner
   * asked to play anyway from that announcement. Both reset per file. */
  private announcedSkips = new Set<number>();
  private dismissedAutoSkips = new Set<number>();
  tracks = $state<Track[]>([]);
  audioDevices = $state<AudioDevice[]>([]);
  audioDevice = $state("");
  subDelay = $state(0);
  subSpeed = $state(1);
  audioDelay = $state(0);
  nightMode = $state(false);
  abA = $state<number | null>(null);
  abB = $state<number | null>(null);
  stats = $state<LiveStats | null>(null);
  queue = $state<QueueItem[]>([]);
  queueIndex = $state(-1);
  folder = $state<string | null>(null);
  videoWidth = $state(0);
  videoHeight = $state(0);
  screenshotPath = $state("");
  defaultScreenshotDir = $state("");
  /// H2.1: the About block shows the running app's version, read from the
  /// bootstrap answer (the three version files agree, see version_check.rs).
  appVersion = $state("");
  ocrOpen = $state(false);
  ocrBusy = $state(false);
  ocrLines = $state<OcrLine[]>([]);
  ocrWidth = $state(0);
  ocrHeight = $state(0);
  ocrLanguages = $state<OcrLanguage[]>([]);
  ocrLanguage = $state("");
  ocrMessage = $state("");
  pictureSubs = $state<PictureSubsStatus>({ running: false, progress: 0, message: "", output: null });
  private picturePoll: ReturnType<typeof setInterval> | null = null;
  history = $state<HistoryEntry[]>([]);
  sleep = $state<SleepTimerState>(idleState());
  youtubeOpen = $state(false);
  youtubeTitle = $state("");
  youtubeUrl = $state("");
  youtubePlaying = $state(false);
  youtubeFailed = $state(false);
  youtubeFullscreen = $state(false);
  ytJob = $state<string | null>(null);
  ytHeights = $state<number[]>([]);
  ytHeight = $state<number | null>(null);
  ytChannel = $state("");
  /** H7: a page link resolved once by "Open a link"; `startYt` reuses it so
   * one open costs one helper run. */
  private ytPrepared: { path: string; video: YtVideoPreview } | null = null;
  /** The link whose file the engine is loading now: its notice ends when the
   * engine answers. A link that is still being looked up is not here yet. */
  private loadWork: number | null = null;
  /** The link that asked for the helper's download. */
  private installWork: number | null = null;
  private historyStamp = 0;
  private miniRestore: { width: number; height: number; top: boolean } | null = null;

  picture = $state<PictureState>({
    brightness: 0,
    contrast: 0,
    saturation: 0,
    gamma: 0,
    aspect: "auto",
    crop: "none",
    rotate: 0,
    flipH: false,
    flipV: false,
    deinterlace: false,
    autoCrop: false,
  });

  private booted = false;
  private systemDark = false;
  private playbackSession = 0;
  private pendingResume: { session: number; source: string; position: number } | null = null;
  private requestedSeek: { path: string; position: number } | null = null;
  /** The path of an old Recent entry that is being opened: its position counts
   * only if the file that loads can be that video. */
  private legacyOpen: string | null = null;
  private explicitSeek: { session: number; source: string; position: number } | null = null;
  /** The path the Library is about to open; the next `openPaths` takes it. */
  libraryOpen: string | null = null;
  private playRequest = 0;
  private detachedHandled = false;
  private get endedHandled() { return this.engineLoad?.handled ?? (this.engineLoad ? false : this.detachedHandled); }
  private set endedHandled(value: boolean) {
    if (this.engineLoad) this.engineLoad.handled = value;
    else this.detachedHandled = value;
  }
  private countdownDismissed = false;
  private holdPreviousSpeed: number | null = null;
  private cropSamples = 0;
  private cropBoxes: BboxSample[] = [];
  private subtitleStorageKey = "";
  // Only sequential loads inherit intent. Track IDs and paths belong to one file.
  private subtitleIntent: boolean | null = null;
  /** Kept when a track without a language tag is picked. */
  private subtitleLang: string | null = null;
  private subtitleRevision = 0;
  private subtitleRestore: number | null = null;
  /** A newer file load invalidates an older timing block's remaining writes. */
  private timingToken = 0;
  /** Pending decoder-drift restoration belongs to this source/session token. */
  private filterRestoreToken = 0;
  /** The completed session's explicit playback must release backend suppression. */
  private completionRestart: { session: number; source: string } | null = null;
  /** Deliberate seek/play/source transitions invalidate older completion work. */
  private playbackIntent = 0;
  private savedHwdec: string | null = null;
  private failedEntries = new Set<string>();
  /** Saved-queue hydration: no snapshot may be written before it settles,
   * and the initial empty queue must never overwrite the saved one. */
  private queueHydrated = false;
  private queueHydration: Promise<void> | null = null;
  private queueSnapshotPending = false;
  /** The explicit queue set before hydration, restored after the saved
   * queue loads so the store's load cannot overwrite it. */
  private deferredQueue: { items: QueueItem[]; index: number } | null = null;
  private saveTimer: ReturnType<typeof setTimeout> | null = null;
  private settingsRevision = 0;
  private saveSequence = 0;
  private appliedSaveSequence = 0;
  private windowSaveTimer: ReturnType<typeof setTimeout> | null = null;
  private seeking = false;
  private version = "";

  get repeat(): RepeatMode {
    return this.settings.repeat;
  }

  get currentTrack(): QueueItem | null {
    return this.queue[this.queueIndex] ?? null;
  }

  get hasNext(): boolean {
    return nextIndex(this.queueState, false) !== null;
  }

  get nextName(): string {
    const index = nextIndex(this.queueState, false);
    return index === null ? "" : this.queue[index]?.name ?? "";
  }

  get queueState() {
    return { items: this.queue, index: this.queueIndex, repeat: this.settings.repeat };
  }

  get chapterTitle(): string {
    if (this.chapter >= 0 && this.chapters[this.chapter]) {
      return this.chapters[this.chapter].title || `Chapter ${this.chapter + 1}`;
    }
    return "";
  }

  get progress(): number {
    if (this.duration <= 0) return 0;
    return clamp(this.position / this.duration, 0, 1);
  }

  get videoLabel(): string {
    return this.videoWidth && this.videoHeight ? `${this.videoWidth} × ${this.videoHeight}` : "";
  }

  get audioTracks(): Track[] {
    return this.tracks.filter((track) => track.type === "audio");
  }

  get subtitleTracks(): Track[] {
    return this.tracks.filter((track) => track.type === "sub");
  }

  get selectedSubtitle(): Track | null {
    return this.subtitleTracks.find((track) => track.selected) ?? null;
  }

  get selectedAudio(): Track | null {
    return this.audioTracks.find((track) => track.selected) ?? null;
  }

  async boot() {
    if (this.booted) return;
    this.booted = true;
    try {
      const boot = await api.bootstrap();
      this.version = boot.version;
      this.settings = boot.settings;
      this.defaultScreenshotDir = boot.screenshotDir;
      this.appVersion = boot.version;
      this.applyVolumeDefaults();
      this.systemDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? true;
      const osTheme = await getCurrentWindow().theme().catch(() => null);
      if (osTheme) this.systemDark = osTheme === "dark";
      this.refreshTheme();
      void getCurrentWindow().onThemeChanged(({ payload }) => {
        this.systemDark = payload === "dark";
        if (this.settings.theme === "system") this.refreshTheme();
      });

      await api.waitMpv();
      // Hydrate the saved queue before anything can write a snapshot (the
      // open-arg listener and an explicit startup file both come later, so
      // explicit startup playback still wins over the restored queue).
      await this.hydrateQueue();
      void this.refreshHistory();
      await setProp("volume", this.settings.volume);
      await setProp("mute", this.settings.muted);
      await setProp("speed", this.settings.speed);
      await setProp("loop-file", this.settings.repeat === "one" ? "inf" : "no");
      await setProp("screenshot-directory", boot.screenshotDir);
      await onMpvEvent((event) => this.handleEvent(event as MpvEventShape));
      await listen<LiveStats>("goose:stats", (event) => this.handleStats(event.payload));
      // H7.3: with the switch on, at most one check a day, and only when both
      // an address and a public key are set (Rust decides and remembers).
      if (this.settings.checkUpdatesAtStart) {
        void checkForUpdates(true);
      }
      await listen<YoutubeStatus>("goose:youtube-status", (event) => {
        const status = event.payload;
        this.youtubeOpen = status.open;
        this.youtubeTitle = status.title;
        this.youtubeUrl = status.url;
        this.youtubePlaying = status.playing;
        this.youtubeFailed = status.loadFailed;
      });
      await listen<{ kind: string; text: string }>("goose:youtube-notice", (event) => {
        if (event.payload.kind === "offline") this.youtubeFailed = true;
        notify(event.payload.text, {
          tone: event.payload.kind === "dropped" ? "warn" : "info",
          ms: 3500,
        });
      });
      await listen<{ host: string; url: string }>("goose:youtube-outside", (event) => {
        // H2: the newest request replaces the waiting one; nothing opens here.
        ui.outside = event.payload;
      });
      await listen<string>("goose:open-arg", (event) => {
        void this.openPath(event.payload);
      });
      await listen<number>("goose:link-helper-download", (event) => {
        if (this.installWork !== null) {
          setLinkWork(this.installWork, `Downloading the link helper, about ${event.payload} MB…`);
        }
      });
      await listen<boolean>("goose:youtube-fullscreen", (event) => {
        void this.setYoutubeFullscreen(event.payload);
      });

      await this.applySubtitleStyle();
      await this.refreshAudioDevices();

      this.setupWindowWatcher();
      this.setupDragDrop();

      await api.startEngine();

      if (boot.args.includes("--controls=shown")) ui.pinned = true;
      const fileArg = boot.args.find((arg) => !arg.startsWith("-"));
      if (fileArg) {
        const disk = boot.args.find((arg) => arg.startsWith("--disk="))?.slice(7);
        await this.openPath(fileArg, disk ? `disk:${disk}` : undefined);
      }
      ui.ready = true;
    } catch (error) {
      console.error("GoosePlayer start failed", error);
      ui.error = error instanceof Error ? error.message : String(error);
      ui.ready = true;
    }
  }

  private applyVolumeDefaults() {
    this.volume = this.settings.volume;
    this.muted = this.settings.muted;
    this.speed = this.settings.speed;
  }

  refreshTheme() {
    const applied = applyTheme(
      document.documentElement,
      this.settings.theme,
      this.systemDark,
      this.settings.accent,
    );
    ui.theme = applied.theme;
  }

  private nextAttempt = 0;
  private engineLoad: {
    attempt: number;
    session: number;
    owner?: import("./engine").PlaybackOwner | null;
    subtitles?: string[];
    earlyErrors?: Set<number>;
    warnedUnknown?: boolean;
    needsRestart?: boolean;
    generation?: number;
    checks?: number;
    checking?: boolean;
    handled?: boolean;
  } | null = null;

  private bindLoad(attempt: number, result: import("./engine").LoadResult) {
    const load = this.engineLoad;
    if (!load || load.attempt !== attempt || load.session !== this.playbackSession) return false;
    if (result === "skipped" || (result && typeof result === "object" &&
        (result.attempt !== attempt || result.session !== load.session))) {
      this.engineLoad = null;
      return false;
    }
    load.owner = result && typeof result === "object" ? result : null;
    if (load.owner && load.earlyErrors?.has(load.owner.entry)) {
      this.onPlaybackError();
      return false;
    }
    if (!load.owner && (load.earlyErrors?.size || load.warnedUnknown)) this.unknownError();
    load.earlyErrors = undefined;
    void this.confirmEnd(); // A short clip may already have ended.
    return true;
  }

  private unknownError() {
    const load = this.engineLoad;
    if (!load) return;
    if (load.owner === null) this.endLoadWork();
    if (load.warnedUnknown) return;
    load.warnedUnknown = true;
    notify("A playback error could not be linked to a file. The queue is unchanged.", { tone: "warn" });
  }

  private intentAck = Promise.resolve(false);
  private planning: { attempt: number } | null = null;

  private async planReplacement(plan: () => Promise<boolean>) {
    const ticket = this.planning = { attempt: this.engineLoad?.attempt ?? 0 };
    this.changeIntent();
    let opened = false;
    try {
      opened = await plan();
      return opened;
    } finally {
      if (this.planning === ticket) {
        this.planning = null;
        const load = this.engineLoad;
        if (load?.attempt === ticket.attempt) {
          // A failed replacement must not act on an end reached during the
          // open. Require a live non-EOF sample before accepting another end.
          // Successful subtitle and new-window opens leave playback alone.
          const restart = !opened && !this.ended && !load.needsRestart;
          this.changeIntent(restart);
          if (restart) load.checks = 8;
          void this.rearm();
          void this.confirmEnd();
        }
      }
    }
  }

  private changeIntent(restart = false) {
    const intent = ++this.playbackIntent;
    const load = this.engineLoad;
    if (load && restart) {
      load.generation = intent;
      load.checks = 0; // Wait for this seek command to return.
      load.needsRestart = true;
    }
    if (!this.ended) this.endedHandled = false;
    const attempt = this.planning ? 0 : load?.attempt ?? 0;
    this.intentAck = api.playbackIntent(attempt, intent, load?.generation ?? 0);
  }

  // Progress is only a hint. Limit probes and never overlap on this attempt.
  private async rearm() {
    const load = this.engineLoad;
    const intent = this.playbackIntent;
    if (this.planning || !load?.needsRestart || !load.owner || !load.checks || load.checking || this.endedHandled) return;
    load.checks--;
    load.checking = true;
    try {
      if (await this.intentAck !== true || this.playbackIntent !== intent) return;
      const state = await api.playbackState(load.owner, intent, load.generation ?? 0);
      if (state === false && this.engineLoad === load && this.playbackIntent === intent && !this.endedHandled) {
        load.needsRestart = false;
      }
    } finally {
      load.checking = false;
    }
  }

  private async confirmEnd() {
    const load = this.engineLoad;
    if (this.planning || !load?.owner || load.session !== this.playbackSession || load.needsRestart || this.endedHandled) return;
    const intent = this.playbackIntent;
    if (await this.intentAck !== true || this.playbackIntent !== intent) return;
    if (await api.playbackState(load.owner, intent, load.generation ?? 0) === true && this.engineLoad === load &&
        load.session === this.playbackSession && intent === this.playbackIntent && !load.needsRestart) {
      await this.onEnded(load.owner);
    }
  }

  private handleEvent(event: MpvEventShape) {
    switch (event.event) {
      case "start-file":
        if (this.path && !this.endedHandled) this.loading = true;
        break;
      case "file-loaded":
        if (!this.endedHandled) void this.onFileLoaded();
        break;
      case "end-file":
        if (event.reason === "eof") {
          if (this.engineLoad?.owner && event.playlist_entry_id === this.engineLoad.owner.entry) void this.confirmEnd();
        } else if (event.reason === "error") {
          const load = this.engineLoad;
          if (!this.path || !load || load.session !== this.playbackSession) return;
          const id = event.playlist_entry_id;
          if (id == null || !Number.isSafeInteger(id) || id <= 0 || load.owner === null) {
            this.unknownError();
          } else if (load.owner === undefined) {
            (load.earlyErrors ??= new Set()).add(id);
          } else if (load.owner.entry === id) {
            this.onPlaybackError();
          }
        }
        break;
      case "playback-restart":
        void this.rearm();
        break;
      case "property-change":
        this.onProperty(String(event.name ?? ""), event.data);
        break;
      default:
        break;
    }
  }

  private onProperty(name: string, data: unknown) {
    switch (name) {
      case "pause":
        this.paused = Boolean(data);
        // A paused file reports no time-pos changes, so record the position
        // now: history is what the tile and the next open resume from.
        if (data === true) this.noteHistory(this.position, true);
        void this.applyAlwaysOnTop();
        break;
      case "time-pos":
        if (!this.seeking && typeof data === "number") {
          void this.rearm();
          this.position = data;
          this.updateCountdown();
          this.noteHistory(data);
          this.updateChapterSkip(data);
        }
        break;
      case "duration":
        if (typeof data === "number" && Number.isFinite(data)) this.duration = data;
        break;
      case "volume":
        if (typeof data === "number") this.volume = data;
        break;
      case "mute":
        this.muted = Boolean(data);
        break;
      case "speed":
        if (typeof data === "number") this.speed = data;
        break;
      case "eof-reached":
        if (data === true) void this.confirmEnd();
        else if (data === false) void this.rearm();
        break;
      case "chapter":
        if (typeof data === "number") this.chapter = data;
        break;
      case "media-title":
        if (typeof data === "string" && data.trim()) {
          this.title = data;
          void getCurrentWindow().setTitle(`${data} — GoosePlayer`);
        }
        break;
      case "filename":
        if (typeof data === "string" && data.trim()) {
          this.name = data;
          if (!this.title) this.title = data;
        }
        break;
      default:
        break;
    }
  }

  /** The session is a new file's, but `path` is still the old one. */
  private pathPending = false;

  private sessionCurrent(session: number, source: string): boolean {
    return !this.pathPending && session === this.playbackSession && source === this.path;
  }

  private completionNeedsRestart(session: number, source: string): boolean {
    return this.completionRestart?.session === session && this.completionRestart.source === source;
  }

  private clearCompletionRestart(session: number, source: string) {
    if (this.completionNeedsRestart(session, source)) this.completionRestart = null;
  }

  private async onFileLoaded() {
    if (!this.path) return;
    const session = this.playbackSession;
    const subtitleRevision = this.subtitleRevision;
    const source = this.path;
    this.loading = false;
    this.endLoadWork();
    this.ended = false;
    this.endedHandled = false;
    this.countdownDismissed = false;
    const duration = (await getProp<number>("duration", "double")) ?? 0;
    const videoWidth = (await getProp<number>("width", "int64")) ?? 0;
    const videoHeight = (await getProp<number>("height", "int64")) ?? 0;
    const subDelay = (await getProp<number>("sub-delay", "double")) ?? 0;
    const subSpeed = (await getProp<number>("sub-speed", "double")) ?? 1;
    const audioDelay = (await getProp<number>("audio-delay", "double")) ?? 0;
    const paused = (await getProp<boolean>("pause", "flag")) ?? false;
    const chapterCount = (await getProp<number>("chapter-list/count", "int64")) ?? 0;
    const chapters: Chapter[] = [];
    for (let index = 0; index < chapterCount; index += 1) {
      const time = await getProp<number>(`chapter-list/${index}/time`, "double");
      if (!this.sessionCurrent(session, source)) return;
      if (time === null) continue;
      const title = (await getProp<string>(`chapter-list/${index}/title`, "string")) ?? "";
      if (!this.sessionCurrent(session, source)) return;
      chapters.push({ title: title || `Chapter ${index + 1}`, time });
    }
    if (!this.sessionCurrent(session, source)) return;
    this.duration = duration;
    this.videoWidth = videoWidth;
    this.videoHeight = videoHeight;
    this.subDelay = subDelay;
    this.subSpeed = subSpeed;
    this.audioDelay = audioDelay;
    this.paused = paused;
    this.chapters = chapters;
    this.chapterSkip = null;
    this.skippedChapter = -1;
    this.manualChapterSeek = -1;
    this.announcedSkips.clear();
    this.dismissedAutoSkips.clear();
    if (isLocalMediaPath(source)) {
      const disk = await this.diskOf(source);
      if (!this.sessionCurrent(session, source)) return;
      this.subtitleStorageKey = subtitleKey(source, disk);
    }
    await this.refreshTracks();
    if (!this.sessionCurrent(session, source)) return;
    if (!this.engineLoad?.subtitles?.length && subtitleRevision === this.subtitleRevision) {
      await this.restoreSubtitle(session);
      if (!this.sessionCurrent(session, source)) return;
    }
    // mpv keeps sub-delay/sub-speed across loads, so a fresh file starts from
    // mpv's own values, not the last file's fix; the remembered pair comes
    // back once a subtitle track is actually showing.
    await this.resetTimingForNewFile();
    if (!this.sessionCurrent(session, source)) return;
    await this.applySubtitleStyle();
    if (!this.sessionCurrent(session, source)) return;
    await this.applyVideoFilters();
    if (!this.sessionCurrent(session, source)) return;
    // A file with no crop of its own must not keep the last file's crop:
    // mpv is told explicitly, so no stale rectangle rides along.
    if (this.picture.crop === "none") {
      await this.writeProp("video-crop", "", () => this.readCrop());
      if (!this.sessionCurrent(session, source)) return;
    }

    const load = this.engineLoad;
    if (load?.session === session && load.subtitles?.length) {
      const subtitles = load.subtitles;
      load.subtitles = undefined;
      for (const subtitle of subtitles) {
        if (!this.sessionCurrent(session, source)) return;
        await this.addSubtitle(subtitle);
        if (!this.sessionCurrent(session, source)) return;
      }
    }

    let resumeNotice = this.pendingResume;
    this.pendingResume = null;
    const asked = this.legacyOpen === source;
    this.legacyOpen = null;
    if (!resumeNotice && !this.explicitSeek && !isStreamUrl(source) && (asked || this.settings.resumeEnabled)) {
      const old = await api.legacyResume(source, duration, asked).catch(() => null);
      if (!this.sessionCurrent(session, source)) return;
      if (old?.position) resumeNotice = { session, source, position: old.position };
      else if (old?.different) {
        notify("The file at this path is another video than the one in Recent, so it starts at the beginning. The old entry is kept.", {
          tone: "warn",
          ms: 8000,
        });
      }
    }
    if (
      resumeNotice !== null &&
      resumeNotice.session === session &&
      resumeNotice.source === source &&
      resumeNotice.position > 3
    ) {
      if (!this.sessionCurrent(session, source)) return;
      await this.seekTo(resumeNotice.position);
      // The switch may have happened while the seek was pending; a stale load
      // must not announce an action for the new file.
      if (!this.sessionCurrent(session, source)) return;
      notifyResumed(formatTime(resumeNotice.position), () =>
        void this.startOver(session, source),
      );
    }
    const explicitNotice = this.explicitSeek;
    this.explicitSeek = null;
    if (
      explicitNotice !== null &&
      explicitNotice.session === session &&
      explicitNotice.source === source &&
      explicitNotice.position > 1
    ) {
      if (!this.sessionCurrent(session, source)) return;
      await this.seekTo(explicitNotice.position);
      if (!this.sessionCurrent(session, source)) return;
      notifyResumed(formatTime(explicitNotice.position), () =>
        void this.startOver(session, source),
      );
    }
    if (!this.sessionCurrent(session, source)) return;
    this.noteHistory(this.position, true);
    this.updateCountdown();
  }

  /** mpv gave up on the file or link: say so and go back to a usable window. */
  private onPlaybackError() {
    const message = playbackErrorMessage(this.path);
    this.engineLoad = null;
    this.playbackSession += 1;
    this.filterRestoreToken += 1;
    this.changeIntent();
    this.completionRestart = null;
    dismissResumedToasts();
    this.pendingResume = null;
    this.requestedSeek = null;
    this.explicitSeek = null;
    this.loading = false;
    this.endLoadWork();
    this.ended = false;
    this.endedHandled = false;
    if (this.path) this.failedEntries.add(this.path);
    notify(message, { tone: "warn", ms: 3200 });
    void this.playUntried();
  }

  /** The next file that has not failed, else the start screen. A Library file
   * refused by `libraryFileHere` never starts, so no engine error follows it. */
  private async playUntried() {
    const next = nextUntriedIndex(this.queueState, this.failedEntries);
    if (next === null) {
      this.showStartScreen();
      return;
    }
    const session = this.playbackSession;
    const { path } = this.queue[next];
    const start = this.playSequential(next);
    const request = this.playRequest;
    await start;
    // A start that was let through has a new session; a newer one, a new request.
    if (session !== this.playbackSession || request !== this.playRequest) return;
    this.failedEntries.add(path);
    await this.playUntried();
  }

  private endLoadWork() {
    if (this.loadWork !== null) endLinkWork(this.loadWork);
    this.loadWork = null;
  }

  private showStartScreen(keepQueue = false) {
    this.engineLoad = null;
    this.playbackSession += 1;
    this.filterRestoreToken += 1;
    this.changeIntent();
    this.completionRestart = null;
    dismissResumedToasts();
    this.endLoadWork();
    this.hasFile = false;
    this.pendingResume = null;
    this.requestedSeek = null;
    this.explicitSeek = null;
    this.path = "";
    this.pathPending = false;
    this.name = "";
    this.title = "";
    this.live = false;
    if (!keepQueue) {
      this.queue = [];
      this.queueIndex = -1;
      queueStore.clearPlayback();
    }
    this.failedEntries.clear();
    this.folder = null;
    this.paused = true;
    void this.refreshHistory();
    this.ended = false;
    this.endedHandled = false;
    this.position = 0;
    this.duration = 0;
    this.chapters = [];
    this.chapter = -1;
    this.tracks = [];
    this.stats = null;
    this.abA = null;
    this.abB = null;
    this.subtitleStorageKey = "";
    this.subtitleIntent = null;
    this.subtitleLang = null;
    this.subtitleRestore = null;
    this.picture.autoCrop = false;
    this.picture.crop = cropForNewFile(this.picture.crop);
    this.cropBoxes = [];
    this.loading = false;
    ui.countdown = null;
    ui.showStats = false;
    void getCurrentWindow().setTitle("GoosePlayer").catch(() => undefined);
  }

  private async restoreSubtitle(session: number) {
    const revision = this.subtitleRevision;
    let choice = await subtitleChoice(this.subtitleStorageKey, this.subtitleTracks,
      (path, disk) => this.onSameDisk(path, disk));
    if (session !== this.playbackSession || revision !== this.subtitleRevision) return;
    // The live values include a change made while this file was still loading.
    const intent = this.engineLoad ? this.subtitleIntent : null;
    let saved = intent !== false && choice !== null;
    if (intent === false) choice = "no";
    if (intent) {
      const match = this.carriedTrack(choice);
      if (match || choice === null || choice === "no") {
        saved = false;
        choice = subtitleTrackToRestore((match ?? this.selectedSubtitle)?.id ?? null, this.subtitleTracks);
      }
    }
    if (choice === null) return;
    const listed = this.subtitleTracks.find((track) => track.id === choice);
    const sidecar = typeof choice === "string" && choice !== "no";
    const write = choice !== (this.selectedSubtitle?.id ?? "no");
    try {
      if (sidecar) await mpv("sub-add", [choice, "select"]);
      else if (write) await setProp("sid", choice);
      if (session !== this.playbackSession || revision !== this.subtitleRevision) return;
      if (saved) {
        // Chosen by the user for this file earlier, so it counts as a pick.
        this.subtitleIntent = choice !== "no";
        this.subtitleLang ||= listed?.lang || null;
      }
      if (!write) return;
      await this.refreshTracks();
      if (session !== this.playbackSession || revision !== this.subtitleRevision) return;
      // mpv tells the language of a sidecar only once it is added.
      if (sidecar && this.selectedSubtitle?.external) this.subtitleLang ||= this.selectedSubtitle.lang || null;
    } catch {
      // A removed sidecar or unavailable track leaves mpv's default intact,
      // but a removed sidecar must not cost the carried language.
      if (!sidecar || !intent || session !== this.playbackSession || revision !== this.subtitleRevision) return;
      const match = this.carriedTrack(null);
      if (!match || match.selected) return;
      await setProp("sid", match.id).catch(() => undefined);
      await this.refreshTracks(session);
    }
  }

  /** The carried language beats this file's saved choice, unless that has it too. */
  private carriedTrack(choice: number | string | null): Track | undefined {
    const lang = this.subtitleLang;
    // mpv has not listed a sidecar that is still a path.
    if (!lang || (typeof choice === "string" && savedSubtitleLang(this.subtitleStorageKey) === lang)) return undefined;
    const matches = this.subtitleTracks.filter((track) => track.lang === lang);
    return matches.find((track) => track.id === choice) ?? matches.find((track) => track.selected) ?? matches[0];
  }

  /** What the next file inherits; a visible track counts when nothing was chosen.
   * Its language does not: only one picked, now or earlier for its file, may
   * overrule mpv's own selection. */
  private subtitleCarry() {
    return {
      intent: this.subtitleIntent ?? (this.selectedSubtitle ? true : null),
      lang: this.subtitleLang,
    };
  }

  private async saveSubtitleChoice(track: Track | null, picked = true) {
    this.subtitleIntent = !!track;
    if (track?.lang && picked) this.subtitleLang = track.lang;
    const key = this.subtitleStorageKey;
    if (!key) return;
    const session = this.playbackSession;
    const revision = this.subtitleRevision;
    const disk = track?.external && track.externalPath && isLocalMediaPath(track.externalPath)
      ? await this.diskOf(track.externalPath) : null;
    if (session === this.playbackSession && revision === this.subtitleRevision) {
      rememberSubtitle(key, track, disk);
    }
  }

  async rememberAddedSubtitle(source: string) {
    const session = this.playbackSession;
    if (!this.sessionCurrent(session, source)) return;
    const revision = ++this.subtitleRevision;
    const added = (await this.refreshTracks()).find((track) => track.type === "sub" && track.selected);
    if (session === this.playbackSession && revision === this.subtitleRevision && added?.external) {
      await this.saveSubtitleChoice(added);
    }
  }

  /** `session` is the caller's: mpv may still list the old file's tracks, and
   * does so until the new file has loaded. Returns what mpv listed either way. */
  private async refreshTracks(session = this.playbackSession): Promise<Track[]> {
    const source = this.path;
    const loaded = !this.loading;
    const count = (await getProp<number>("track-list/count", "int64")) ?? 0;
    const tracks: Track[] = [];
    for (let index = 0; index < count; index += 1) {
      const prefix = `track-list/${index}`;
      const external = Boolean(await getProp<boolean>(`${prefix}/external`, "flag"));
      tracks.push({
        id: (await getProp<number>(`${prefix}/id`, "int64")) ?? 0,
        type: (await getProp<string>(`${prefix}/type`, "string")) ?? "",
        title: (await getProp<string>(`${prefix}/title`, "string")) ?? "",
        lang: (await getProp<string>(`${prefix}/lang`, "string")) ?? "",
        codec: (await getProp<string>(`${prefix}/codec`, "string")) ?? "",
        selected: Boolean(await getProp<boolean>(`${prefix}/selected`, "flag")),
        external,
        externalPath: external ? await getProp<string>(`${prefix}/external-filename`) ?? undefined : undefined,
        default: Boolean(await getProp<boolean>(`${prefix}/default`, "flag")),
        image: Boolean(await getProp<boolean>(`${prefix}/image`, "flag")),
        albumart: Boolean(await getProp<boolean>(`${prefix}/albumart`, "flag")),
      });
    }
    if (loaded && !this.loading && this.sessionCurrent(session, source)) this.tracks = tracks;
    return tracks;
  }

  private async refreshAudioDevices() {
    if (this.audioDevices.length) return;
    const count = (await getProp<number>("audio-device-list/count", "int64")) ?? 0;
    const devices: { name: string; description: string }[] = [];
    for (let index = 0; index < count; index += 1) {
      const name = (await getProp<string>(`audio-device-list/${index}/name`, "string")) ?? "";
      if (!name) continue;
      const description =
        (await getProp<string>(`audio-device-list/${index}/description`, "string")) ?? name;
      devices.push({ name, description });
    }
    this.audioDevices = devices;
  }

  private async onEnded(owner?: import("./engine").PlaybackOwner) {
    if (!this.path) return;
    if (this.endedHandled) return;
    const session = this.playbackSession;
    const source = this.path;
    const duration = this.duration;
    const playbackIntent = this.playbackIntent;
    this.endedHandled = true;
    if (this.picture.autoCrop) {
      // A short clip can end while the detection is still running.
      await this.finishAutoCrop(bboxRect(this.cropBoxes));
    }
    // A removed disk ends the file like its last frame does.
    const lost =
      !isStreamUrl(source) && await api.sourceLost(source).catch(() => null);
    // The source, session or playback intent may have changed while crop work
    // was pending; a stale completion must not touch the new state.
    if (
      !this.sessionCurrent(session, source) ||
      playbackIntent !== this.playbackIntent
    ) {
      return;
    }
    if (owner && typeof lost !== "boolean") {
      this.endedHandled = false;
      return;
    }
    if (owner) {
      const confirmed = await api.playbackState(owner, playbackIntent, this.engineLoad?.generation ?? 0);
      if (!this.sessionCurrent(session, source) || this.engineLoad?.owner !== owner ||
          playbackIntent !== this.playbackIntent) return;
      if (confirmed !== true) {
        this.endedHandled = false;
        return;
      }
      this.engineLoad.needsRestart = true;
    }
    if (lost) {
      notify(
        `Stopped: the disk with ${this.name} was disconnected. Your place in the video is kept. ` +
          "Connect the disk and open the video again.",
        { tone: "warn", ms: 8000 },
      );
      await this.goHome();
      return;
    }
    this.ended = true;
    this.paused = true;
    ui.countdown = null;
    this.noteHistory(duration, true);
    if (this.settings.resumeEnabled && source) {
      this.completionRestart = { session, source };
      void api.clearResume(source, session);
    }
    if (this.settings.repeat === "one") return;
    // "Repeat all" with one file means the same file again.
    if (this.settings.repeat === "all" && this.queue.length === 1) {
      await this.replay();
      return;
    }
    if (!this.settings.autoplayNext || this.countdownDismissed) {
      void this.refreshHistory();
      if (this.settings.afterPlayback !== "nothing") {
        await this.runAfterPlayback(this.settings.afterPlayback);
      }
      return;
    }
    const target = nextIndex(this.queueState, true);
    if (target !== null) {
      await this.playSequential(target);
      return;
    }
    void this.refreshHistory();
    if (this.settings.afterPlayback !== "nothing") {
      await this.runAfterPlayback(this.settings.afterPlayback);
    }
  }

  private updateCountdown() {
    if (!this.settings.autoplayNext || this.settings.repeat === "one") {
      ui.countdown = null;
      return;
    }
    const remaining = this.duration - this.position;
    if (this.countdownDismissed || remaining > 10 || remaining <= 0.2) {
      ui.countdown = null;
      return;
    }
    const target = nextIndex(this.queueState, true);
    if (target === null) {
      ui.countdown = null;
      return;
    }
    ui.countdown = {
      name: this.queue[target]?.name ?? "",
      seconds: Math.max(1, Math.ceil(remaining)),
      target,
    };
  }

  // ---------- opening files ----------

  async openFileDialog() {
    try {
      const selected = await openDialog({
        multiple: true,
        directory: false,
        title: "Open media",
        filters: [
          { name: "Media", extensions: [...MEDIA_EXTENSIONS] },
          { name: "Playlists", extensions: ["m3u", "m3u8", "pls"] },
          { name: "Subtitles", extensions: [...SUBTITLE_EXTENSIONS] },
        ],
      });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      await this.openPaths(paths);
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  /** `volume` is the disk of a history entry, empty when the entry has none. */
  async openAt(path: string, position: number | null, volume?: string): Promise<boolean> {
    const seek = position && position > 1 ? { path, position } : null;
    if (isStreamUrl(path)) {
      this.requestedSeek = seek;
      return await this.openPath(path);
    }
    const from = volume === undefined ? undefined : volume ? (`disk:${volume}` as const) : "recent";
    return await this.openPath(path, from, volume === "" ? null : seek);
  }

  /** Whether this open actually succeeded. Failures are already reported
   * (a notice); callers such as the folder browser use the outcome to decide
   * whether to close, instead of guessing from `hasFile`, which an earlier
   * file can leave true. */
  async openPath(
    path: string,
    from?: "library" | "recent" | `disk:${string}`,
    seek: { path: string; position: number } | null = null,
    subtitles: string[] = [],
  ): Promise<boolean> {
    const target = path.trim();
    if (!target) return false;
    return this.planReplacement(() => this.planPath(target, from, seek, subtitles));
  }

  private async planPath(target: string, from: "library" | "recent" | `disk:${string}` | undefined,
                         seek: { path: string; position: number } | null, subtitles: string[]): Promise<boolean> {
    const request = ++this.playRequest;
    const session = this.playbackSession;
    // Disk labels can finish in the meantime. Only a change of occurrences counts as an edit.
    const entries = queueStore.state.entries;
    const stale = () =>
      request !== this.playRequest || session !== this.playbackSession ||
      entries.length !== queueStore.state.entries.length ||
      entries.some((entry, index) => entry.uid !== queueStore.state.entries[index].uid);
    // Before anything else: a refusal must leave the queue as it is.
    if (from && (!(await this.fileHere(target, from)) || stale())) return false;
    if (this.hasFile && this.settings.openInNewWindow && !isStreamUrl(target)) {
      try {
        const disk = from?.startsWith("disk:") ? from.slice(5) : await this.diskOf(target);
        if (stale()) return false;
        await api.openInNewWindow(target, disk);
        notify("Opened in a new window");
        return true;
      } catch (error) {
        notify(String(error), { tone: "warn" });
      }
    }
    try {
      if (isStreamUrl(target)) {
        return await this.openLink(target, subtitles);
      }
      const plan = await api.planOpen(target);
      if (stale()) return false;
      if (plan.kind === "subtitle") {
        return await this.addSubtitle(target);
      }
      if (plan.kind === "playlist") {
        return await this.openPlaylistFile(target, stale, subtitles);
      }
      if (plan.kind === "url") {
        return await this.openLink(target, subtitles);
      }
      if (from === "library") plan.queue = plan.queue.map((item) => ({ ...item, kind: "library" }));
      const selected = plan.queue[plan.index];
      if (!selected) return false;
      // Recheck the actual selection before replacing or persisting the live queue.
      if (from) {
        if (!(await this.fileHere(selected.path, from)) || stale()) return false;
        if (from.startsWith("disk:")) selected.kind = from as `disk:${string}`;
      }
      // Only a local start consumes these. No await before playItem takes the seek.
      this.requestedSeek = seek;
      this.legacyOpen = from === "recent" ? target : null;
      return await this.loadQueue(plan, !!from, subtitles);
    } catch (error) {
      notify(String(error), { tone: "warn" });
      return false;
    }
  }

  /** Whether a file is on the disk it was queued or listed from ("disk:…"), or
   * else on the disk its Library folder was tracked on. Another disk under the same letter can hold a different video at the same path,
   * whose position would then be saved as this one's. Asked at every start, so
   * a disk that changed in the meantime is noticed too. Files opened from
   * Folders, a dialog or a drop are not asked about. */
  private async fileHere(path: string, kind: string): Promise<boolean> {
    try {
      let away: string | undefined;
      if (kind.startsWith("disk:")) {
        const disks = await api.sourceDisks([path]);
        if (disks && disks[0] !== kind.slice(5)) away = path;
      } else {
        // Without a recorded disk, only a tracked folder can tell.
        away = (await api.libraryOfflineSources(path))?.[0];
      }
      if (!away) return true;
      notify(
        `Not played: ${away} is not connected, or another disk now has its place. ` +
          "Connect the original disk and try again. To play what is there now, open it from Folders.",
        { tone: "warn", ms: 8000 },
      );
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
    return false;
  }

  /** Whether this open actually succeeded; see `openPath`. */
  async openPaths(paths: string[]): Promise<boolean> {
    const library = this.libraryOpen;
    this.libraryOpen = null;
    const list = paths.filter((path) => path.trim());
    if (!list.length) return false;
    const subtitles = list.filter(isSubtitlePath);
    const media = list.filter((path) => !isSubtitlePath(path));
    if (!media.length) {
      let opened = true;
      const session = this.playbackSession;
      for (const subtitle of subtitles) {
        if (session !== this.playbackSession) return false;
        opened = (await this.addSubtitle(subtitle)) && opened;
      }
      return opened;
    }
    if (media.length === 1) {
      return await this.openPath(media[0], media[0] === library ? "library" : undefined, null, subtitles);
    }
    try {
      return await this.planReplacement(async () => {
        const request = ++this.playRequest;
        const session = this.playbackSession;
        const plan = await api.planPaths(media);
        if (request !== this.playRequest || session !== this.playbackSession) return false;
        return this.loadQueue(plan, false, subtitles);
      });
    } catch (error) {
      notify(String(error), { tone: "warn" });
      return false;
    }
  }

  /** Whether this open actually succeeded; see `openPath`. */
  async openLink(text: string, subtitles: string[] = []): Promise<boolean> {
    const work = beginLinkWork();
    try {
      return await this.planReplacement(() => this.openLinkNow(text, work, ++this.playRequest, subtitles));
    } finally {
      // Once the engine has the file, its answer ends the notice.
      if (this.loadWork !== work) endLinkWork(work);
    }
  }

  private async openLinkNow(text: string, work: number, request: number, subtitles: string[]): Promise<boolean> {
    const session = this.playbackSession;
    const current = () => request === this.playRequest && session === this.playbackSession;
    if (!isDirectLink(text)) {
      return await this.openPageLink(text, work, current, subtitles);
    }
    try {
      const result = await api.resolveLink(text);
      if (!current()) return false;
      if (result.kind === "stream") {
        const name = baseName(result.url) || result.url;
        this.queue = [{ path: result.url, name, duration: null }];
        this.failedEntries.clear();
        this.folder = null;
        queueStore.replaceFromPlayback(this.queue, 0);
        return await this.playIndex(0, work, false, subtitles);
      }
      if (!result.entries.length) {
        notify("That playlist has no playable entries.", { tone: "warn" });
        return false;
      }
      ui.playlist = result.entries;
      ui.playlistTitle = formatPlaylistChannels(result.entries.length);
      if (result.skipped > 0) {
        this.warnSkipped(result.skipped);
      }
      ui.dialog = "playlist";
      return true;
    } catch (error) {
      if (!current()) return false;
      notify(String(error), { tone: "warn" });
      return false;
    }
  }

  /** A page link (YouTube, Twitch, Vimeo, …) goes through the link helper. */
  private async openPageLink(url: string, work: number, current: () => boolean, subtitles: string[]): Promise<boolean> {
    try {
      let tools = await api.ytToolsStatus();
      if (!current()) return false;
      if (!tools.installed) {
        // A second link while the first one waits is refused by Rust.
        this.installWork ??= work;
        try {
          tools = await api.ytInstall();
        } finally {
          if (this.installWork === work) this.installWork = null;
        }
        if (!current()) return false;
        setLinkWork(work, "Opening the link…");
      }
      if (!tools.installed) return false;
      const result = await api.ytResolve(url, false);
      if (!current()) return false;
      if (result.kind === "playlist") {
        return await this.queueYtPlaylist(result.playlist, subtitles);
      }
      const video = result.video;
      // H7: the resolve above is this open's one helper run; `startYt` reuses
      // this preview instead of resolving the same page again.
      this.ytPrepared = { path: url, video };
      this.ytJob = video.job;
      this.ytHeights = video.heights;
      this.ytChannel = video.channel;
      this.queue = [{ path: url, name: video.title, duration: video.duration, kind: "yt" }];
      this.failedEntries.clear();
      this.folder = null;
      queueStore.replaceFromPlayback(this.queue, 0);
      const opened = await this.playIndex(0, work, false, subtitles);
      const list = playlistIdOf(url);
      if (opened && list) {
        notify(`Playing “${video.title}”.`, {
          ms: 7000,
          action: { label: "Add the whole playlist", run: () => void this.addYtPlaylist(list) },
        });
      }
      return opened;
    } catch (error) {
      if (!current()) return false;
      await this.ytFailure(url, String(error));
      return false;
    }
  }

  private async queueYtPlaylist(preview: YtPlaylistPreview, subtitles: string[]): Promise<boolean> {
    this.queue = preview.entries.map((entry) => ({
      path: entry.url,
      name: entry.title,
      duration: null,
      kind: "yt" as const,
    }));
    this.failedEntries.clear();
    this.folder = null;
    queueStore.replaceFromPlayback(this.queue, 0);
    if (preview.truncated) {
      notify(`The playlist was cut at 200 entries${preview.title ? ` (“${preview.title}”)` : ""}.`, {
        tone: "warn",
        ms: 5000,
      });
    }
    return await this.playIndex(0, null, false, subtitles);
  }

  async addYtPlaylist(list: string) {
    try {
      const url = `https://www.youtube.com/playlist?list=${encodeURIComponent(list)}`;
      const result = await api.ytResolve(url, true);
      if (result.kind !== "playlist") return;
      const entries = result.playlist.entries.map((entry) => ({
        path: entry.url,
        name: entry.title,
        duration: null,
        kind: "yt" as const,
      }));
      this.queue = [...this.queue, ...entries].slice(0, 200);
      queueStore.replaceFromPlayback(this.queue, this.queueIndex);
      notify(`Added ${entries.length} videos to the queue.`, { tone: "ok" });
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  private async startYt(
    item: QueueItem,
    resume: number | null,
    work: number | null,
    session: number,
    explicit: number | null,
  ): Promise<boolean> {
    const load = this.engineLoad;
    if (!load || load.session !== session) return false;
    try {
      // H7: one helper run per open. `openPageLink` already resolved this
      // page; a resume, a `gooseplayer:` link and a queue entry arrive here
      // with nothing prepared and resolve exactly once.
      let video: YtVideoPreview | null =
        this.ytPrepared && this.ytPrepared.path === item.path ? this.ytPrepared.video : null;
      this.ytPrepared = null;
      if (!video) {
        const result = await api.ytResolve(item.path, false);
        if (session !== this.playbackSession || this.engineLoad !== load) return false;
        if (result.kind !== "video") throw new Error("That link is a playlist, not a video.");
        video = result.video;
      }
      if (session !== this.playbackSession || this.engineLoad !== load) return false;
      this.ytJob = video.job;
      this.ytHeights = video.heights;
      this.ytChannel = video.channel;
      this.title = video.title;
      this.name = video.title;
      this.duration = video.duration ?? 0;
      this.live = video.isLive;
      this.chapters = video.chapters.map((chapter) => ({ time: chapter.start, title: chapter.title }));
      this.chapterSkip = null;
      this.announcedSkips.clear();
      this.dismissedAutoSkips.clear();
      const start = explicit !== null ? explicit : resume;
      const height = this.preferredHeight(video.heights);
      this.ytHeight = height;
      this.loadWork = work;
      const owner = await api.ytPlay(video.job, height, start, session, load.attempt);
      if (session !== this.playbackSession || this.engineLoad !== load) return false;
      if (!this.bindLoad(load.attempt, owner)) return false;
      if (session !== this.playbackSession || this.engineLoad !== load) return false;
      await this.writeProp("pause", false, () => this.readPause()).catch(() => undefined);
      return true;
    } catch (error) {
      if (session !== this.playbackSession || this.engineLoad !== load) return false;
      this.engineLoad = null;
      this.loading = false;
      if (this.loadWork === work) this.endLoadWork();
      await this.ytFailure(item.path, String(error));
      return false;
    }
  }

  private preferredHeight(heights: number[]): number | null {
    const screen = typeof window !== "undefined" ? window.screen.height : 1080;
    const wanted = Number(localStorage.getItem("gooseplayer.ytHeight") ?? "");
    if (Number.isFinite(wanted) && wanted > 0 && heights.includes(wanted)) return wanted;
    const fitting = heights.filter((height) => height <= screen);
    if (fitting.length) return Math.max(...fitting);
    return heights.length ? Math.min(...heights) : null;
  }

  async setYtHeight(height: number) {
    if (!this.ytJob || this.planning) return;
    this.ytHeight = height;
    localStorage.setItem("gooseplayer.ytHeight", String(height));
    const start = this.position > 1 ? this.position : null;
    const session = this.playbackSession;
    this.planning = null;
    const load = this.engineLoad = { session, attempt: ++this.nextAttempt };
    this.changeIntent();
    this.endedHandled = false;
    this.ended = false;
    try {
      const result = await api.ytPlay(this.ytJob, height, start, session, load.attempt);
      if (!this.bindLoad(load.attempt, result)) return;
      notify(`Quality: ${height}p`, { ms: 1600 });
    } catch (error) {
      if (this.engineLoad !== load || session !== this.playbackSession) return;
      this.engineLoad = null;
      notify(String(error), { tone: "warn" });
    }
  }

  private async ytFailure(url: string, message: string) {
    const host = hostOf(url);
    const youtube = host === "youtube.com" || host.endsWith(".youtube.com") || host === "youtu.be";
    notify(message, {
      tone: "warn",
      ms: 9000,
      action: youtube
        ? { label: "Open in the YouTube view", run: () => void this.toggleYoutube(url) }
        : { label: "Open in browser", run: () => void api.openExternal(url).catch(() => undefined) },
    });
    // K2.7/H9: the update offer only for a reason that is not about the video
    // itself; a video that does not exist is not an out-of-date helper.
    if (!updateHintFor(message)) return;
    void api
      .ytToolsStatus()
      .then((tools) => {
        if (!tools.installed) return;
        notify("If this link worked before, the link helper may be out of date.", {
          tone: "warn",
          ms: 9000,
          action: {
            label: "Update the link helper",
            run: () => {
              void api
                .ytUpdate()
                .then((info) => notify(info.message, { tone: "ok", ms: 6000 }))
                .catch((error) => notify(String(error), { tone: "warn" }));
            },
          },
        });
      })
      .catch(() => undefined);
  }

  /** H2: the button under the view's outside-link message. The page sends the
   * address the message shows; Rust opens it only while the view's waiting
   * request is still that same address, and takes it once. So a second press
   * opens nothing, and a press on a message that a newer request replaced
   * opens nothing either: then Rust answers null and the bar gives a warning
   * instead of staying silent about it. */
  async openWaitingOutside() {
    const shown = ui.outside;
    if (!shown) return;
    let stale = false;
    try {
      stale = (await api.youtubeOpenWaiting(shown.url)) === null;
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
    // Only the message that was pressed goes away. A newer request that came
    // in meanwhile stays on the bar; its own click opens it.
    if (ui.outside === shown) ui.outside = null;
    if (stale) notify("That request is gone.", { tone: "warn" });
  }

  async playPlaylistEntry(index: number) {
    if (!ui.playlist[index]) return;
    const entries = ui.playlist;
    ui.dialog = null;
    this.queue = entries.map((entry) => ({ path: entry.url, name: entry.name, duration: null }));
    this.failedEntries.clear();
    this.folder = null;
    queueStore.replaceFromPlayback(this.queue, index);
    void this.nameDisks();
    await this.playIndex(index);
  }

  private async openPlaylistFile(path: string, stale: () => boolean, subtitles: string[]): Promise<boolean> {
    const result = await api.resolveLink(path);
    if (stale()) return false;
    if (result.kind === "stream") {
      this.queue = [{ path: result.url, name: baseName(result.url) || result.url, duration: null }];
      this.failedEntries.clear();
      this.folder = null;
      queueStore.replaceFromPlayback(this.queue, 0);
      return await this.playIndex(0, null, false, subtitles);
    }
    if (!result.entries.length) {
      notify("That playlist has no playable entries.", { tone: "warn" });
      return false;
    }
    ui.playlist = result.entries;
    ui.playlistTitle = `${baseName(path)} — ${formatEntries(result.entries.length)}`;
    if (result.skipped > 0) {
      this.warnSkipped(result.skipped);
    }
    ui.dialog = "playlist";
    return true;
  }

  /** "1 entry skipped…", not "1 entries skipped…". */
  private warnSkipped(skipped: number) {
    const address = skipped === 1 ? "its" : "their";
    notify(`${formatEntries(skipped)} skipped because ${address} address is not allowed.`, {
      tone: "warn",
      ms: 5000,
    });
  }

  private async loadQueue(plan: OpenPlan, checked: boolean, subtitles: string[]): Promise<boolean> {
    if (!plan.queue.length) {
      notify("No playable file was found.", { tone: "warn" });
      return false;
    }
    this.queue = plan.queue;
    this.failedEntries.clear();
    this.folder = plan.folder;
    const bound = plan.queue[plan.index]?.kind?.startsWith("disk:") === true;
    queueStore.replaceFromPlayback(this.queue, plan.index, !bound);
    if (bound) queueStore.deferPlaybackSave();
    void this.nameDisks();
    return await this.playIndex(plan.index, null, checked, subtitles);
  }

  private playSequential(index: number) {
    return this.playIndex(index, null, false, [], true);
  }

  /** `opened` is the notice of a link that is being opened already; a link
   * from the queue gets its own here. */
  private async playIndex(index: number, opened: number | null = null, checked = false, subtitles: string[] = [], sequential = false): Promise<boolean> {
    const item = this.queue[index];
    if (!item) return false;
    return this.planReplacement(() => this.planIndex(item, index, opened, checked, subtitles, sequential));
  }

  private async planIndex(item: QueueItem, index: number, opened: number | null, checked: boolean, subtitles: string[], sequential: boolean) {
    const request = ++this.playRequest;
    if (!checked && (item.kind === "library" || item.kind?.startsWith("disk:"))) {
      const session = this.playbackSession;
      const here = await this.fileHere(item.path, item.kind);
      // A newer start, the start screen or a queue edit wins over this one.
      if (request !== this.playRequest || session !== this.playbackSession) return false;
      if (!here) {
        queueStore.setCurrentIndex(this.queueIndex);
        return false;
      }
      if (this.queue[index]?.path !== item.path) return false;
    }
    // The engine drops what it was loading for this one.
    this.endLoadWork();
    const work = opened ?? (isStreamUrl(item.path) ? beginLinkWork() : null);
    try {
      return await this.playItem(item, index, work, subtitles, sequential);
    } finally {
      if (work !== null && work !== opened && this.loadWork !== work) endLinkWork(work);
    }
  }

  private async playItem(item: QueueItem, index: number, work: number | null, subtitles: string[], sequential: boolean): Promise<boolean> {
    const carry = sequential ? this.subtitleCarry() : null;
    this.subtitleIntent = carry?.intent ?? null;
    this.subtitleLang = carry?.lang ?? null;
    // A switch from before a direct open has no say in what follows it.
    if (!sequential) this.subtitleRevision += 1;
    // Another Next before this file loads must not inherit from the old tracks,
    // and an Off picked now is not a choice for the old file.
    this.tracks = [];
    this.subtitleStorageKey = "";
    // Switching playback starts a new session before any await: the old
    // resume notice and its saved action can no longer touch this file.
    const revision = queueStore.queueRevision;
    const session = ++this.playbackSession;
    this.pathPending = true;
    this.planning = null;
    const load = this.engineLoad = { session, attempt: ++this.nextAttempt, subtitles };
    this.ytJob = null;
    this.filterRestoreToken += 1;
    this.changeIntent();
    this.completionRestart = null;
    dismissResumedToasts();
    const explicit =
      this.requestedSeek && this.requestedSeek.path === item.path
        ? this.requestedSeek.position
        : null;
    this.requestedSeek = null;
    this.pendingResume = null;
    this.explicitSeek = null;
    await api.flushResume().catch(() => undefined);
    if (session !== this.playbackSession) return false;
    this.queueIndex = index;
    queueStore.setCurrentIndex(index);
    this.path = item.path;
    this.pathPending = false;
    this.name = item.name;
    this.title = item.name;
    this.hasFile = true;
    this.loading = true;
    this.ended = false;
    this.endedHandled = false;
    this.countdownDismissed = false;
    this.position = 0;
    this.duration = 0;
    this.live = false;
    this.chapters = [];
    this.chapter = -1;
    this.abA = null;
    this.abB = null;
    this.tracks = [];
    this.stats = null;
    this.subtitleRestore = null;
    this.cropBoxes = [];
    this.picture.autoCrop = false;
    // A detected rectangle belongs to the file it was found on; a named
    // aspect preset is recomputed for the new frame.
    this.picture.crop = cropForNewFile(this.picture.crop);
    // Keep the copy decoder across the load while a filter stays on. Without
    // a filter the configured mode comes back before the next file.
    if (!this.picture.flipH && !this.picture.flipV) await this.restoreHwdec();
    if (session !== this.playbackSession) return false;
    ui.countdown = null;
    let resume: number | null = null;
    if (explicit === null && this.settings.resumeEnabled) {
      resume = await this.resumePositionFor(item.path);
      if (session !== this.playbackSession) return false;
    }
    if (explicit !== null) {
      this.explicitSeek = { session, source: item.path, position: explicit };
    } else if (resume !== null && resume > 3) {
      this.pendingResume = { session, source: item.path, position: resume };
    }
    if (item.kind === "yt") {
      return await this.startYt(item, resume, work, session, explicit);
    }
    const expectedVolume = item.kind?.startsWith("disk:") && !isStreamUrl(item.path)
      ? item.kind.slice(5) : undefined;
    try {
      this.loadWork = work;
      const result = await loadMedia(item.path, null, session, expectedVolume, load.attempt);
      if (session !== this.playbackSession) return false;
      if (result === "volume_refused" || result === "volume_refused_stop_failed") {
        this.legacyOpen = null;
        this.showStartScreen(queueStore.queueRevision !== revision);
        const warning = result === "volume_refused_stop_failed" ? " Could not stop playback." : "";
        notify(`Connect the original disk and try again.${warning}`, { tone: "warn" });
        return false;
      }
      queueStore.finishPlaybackSave();
      if (!this.bindLoad(load.attempt, result)) return false;
      if (session !== this.playbackSession) return false;
      // mpv can keep an old absolute crop across a load when the new frame is
      // big enough; clear it before the first frame is seen.
      if (this.picture.crop === "none" && !this.picture.autoCrop) {
        await this.writeProp("video-crop", "", () => this.readCrop());
        if (session !== this.playbackSession) return false;
      }
      // mpv keeps `pause=yes` across `loadfile`; a freshly opened file plays.
      await this.writeProp("pause", false, () => this.readPause());
      return true;
    } catch (error) {
      if (session !== this.playbackSession) return false;
      this.engineLoad = null;
      // Ordinary load failures retain the planned queue as before.
      queueStore.finishPlaybackSave();
      this.loading = false;
      this.endLoadWork();
      notify(String(error), { tone: "warn" });
      return false;
    }
  }

  private async startOver(session: number, source: string) {
    // The action belongs to one playback session and one source file. A later
    // file (even the same path, reopened) has a new session and is not touched.
    if (!this.sessionCurrent(session, source)) return;
    await this.seekTo(0);
    if (!this.sessionCurrent(session, source)) return;
    // Fix 7: clearing one source removes both its history row and its resume
    // entries, including the resume.json fallback.
    try {
      await historyApi.clearOne(source);
    } catch (error) {
      notify(`Could not clear the watch progress: ${this.failureText(error)}`, {
        tone: "warn",
        ms: 4000,
      });
      return;
    }
    if (!this.sessionCurrent(session, source)) return;
    // The player is now at zero in this session; release the cleared-source
    // suppression only for this explicit playback session.
    void api.saveResume(source, 0, this.duration, session).catch(() => undefined);
    this.clearCompletionRestart(session, source);
    this.history = this.history.filter((entry) => entry.source !== source);
  }

  private setupWindowWatcher() {
    const window = getCurrentWindow();
    const save = () => {
      if (this.windowSaveTimer) clearTimeout(this.windowSaveTimer);
      this.windowSaveTimer = setTimeout(() => {
        void api.saveWindowState().catch(() => undefined);
      }, 600);
    };
    void window.onResized(async () => {
      ui.fullscreen = await window.isFullscreen().catch(() => false);
      ui.maximized = await window.isMaximized().catch(() => false);
      save();
    });
    void window.onMoved(save);
  }

  private setupDragDrop() {
    const webview = getCurrentWebview();
    void webview.onDragDropEvent((event) => {
      const payload = event.payload as {
        type: string;
        paths?: string[];
        position?: { x: number; y: number };
      };
      if (payload.type === "enter" || payload.type === "over") {
        ui.dropActive = true;
      } else if (payload.type === "drop") {
        ui.dropActive = false;
        void this.openPaths(payload.paths ?? []);
      } else if (payload.type === "leave") {
        ui.dropActive = false;
      }
    });
  }

  // ---------- writes that follow mpv ----------

  private propertyLabel(name: string): string {
    const labels: Record<string, string> = {
      volume: "Volume",
      mute: "Mute",
      speed: "Speed",
      pause: "Play / pause",
      sid: "Subtitle track",
      aid: "Audio track",
      "sub-delay": "Subtitle delay",
      "audio-delay": "Audio delay",
      "audio-device": "Audio output",
      brightness: "Brightness",
      contrast: "Contrast",
      saturation: "Saturation",
      gamma: "Gamma",
      "video-aspect-override": "Aspect",
      "video-rotate": "Rotate",
      deinterlace: "Deinterlace",
      "video-crop": "Crop",
      vf: "Picture filter",
      af: "Night mode",
      "loop-file": "Repeat",
      "ab-loop-a": "A-B loop start",
      "ab-loop-b": "A-B loop end",
    };
    return labels[name] ?? name;
  }

  private failureText(error: unknown): string {
    const text = error instanceof Error ? error.message : String(error);
    return text.length > 90 ? `${text.slice(0, 87)}…` : text;
  }

  /**
   * Write one mpv property. A refusal is shown, and the page takes mpv's value
   * back instead of keeping the one it hoped for.
   */
  private async writeProp(
    name: string,
    value: string | number | boolean,
    readBack?: () => Promise<void>,
  ): Promise<boolean> {
    try {
      await setProp(name, value);
      return true;
    } catch (error) {
      notify(`${this.propertyLabel(name)}: ${this.failureText(error)}`, {
        tone: "warn",
        ms: 3000,
      });
      if (readBack) await readBack().catch(() => undefined);
      return false;
    }
  }

  private async readNumber(name: string, apply: (value: number) => void): Promise<void> {
    const value = await getProp<number>(name, "double");
    if (value !== null) apply(value);
  }

  private async readFlag(name: string, apply: (value: boolean) => void): Promise<void> {
    const value = await getProp<boolean>(name, "flag");
    if (value !== null) apply(value);
  }

  private async readText(name: string, apply: (value: string) => void): Promise<void> {
    const value = await getProp<string>(name, "string");
    if (value !== null) apply(value);
  }

  private readVolume() {
    return this.readNumber("volume", (value) => (this.volume = value));
  }

  private readMute() {
    return this.readFlag("mute", (value) => (this.muted = value));
  }

  private readSpeed() {
    return this.readNumber("speed", (value) => (this.speed = value));
  }

  private readPause() {
    return this.readFlag("pause", (value) => (this.paused = value));
  }

  private readPictureNumber(name: string, apply: (value: number) => void) {
    return this.readNumber(name, apply);
  }

  private async readVideoFilters() {
    const vf = (await getProp<string>("vf")) ?? "";
    this.picture.flipH = /(?:^|,)hflip(?:,|$)/.test(vf);
    this.picture.flipV = /(?:^|,)vflip(?:,|$)/.test(vf);
    this.picture.autoCrop = vf.includes("@gpcrop:");
  }

  private async readCrop() {
    const crop = (await getProp<string>("video-crop")) ?? "";
    this.picture.crop = crop.trim() ? crop : "none";
  }

  private async cyclePause() {
    this.filterRestoreToken += 1;
    this.changeIntent();
    try {
      await mpv("cycle", ["pause"]);
    } catch (error) {
      notify(`Play / pause: ${this.failureText(error)}`, { tone: "warn", ms: 3000 });
      await this.readPause().catch(() => undefined);
    }
  }

  // ---------- transport ----------

  async togglePlay() {
    this.filterRestoreToken += 1;
    this.changeIntent();
    if (!this.hasFile) return;
    const session = this.playbackSession;
    const source = this.path;
    const duration = this.duration;
    const restartAtZero = this.ended;
    const restartCompleted =
      restartAtZero || this.completionNeedsRestart(session, source);
    if (restartCompleted) {
      this.ended = false;
      this.endedHandled = false;
      // Explicit playback after completion establishes fresh playback
      // ownership before the completed session's suppression blocks writes.
      await api.saveResume(source, 0, duration, session).catch(() => undefined);
      if (!this.sessionCurrent(session, source)) return;
      this.clearCompletionRestart(session, source);
      if (restartAtZero) {
        await this.seekTo(0);
        if (!this.sessionCurrent(session, source)) return;
      }
      await this.writeProp("pause", false, () => this.readPause());
      return;
    }
    await this.cyclePause();
  }

  async replay() {
    this.filterRestoreToken += 1;
    this.changeIntent(true);
    if (!this.hasFile) return;
    const session = this.playbackSession;
    const source = this.path;
    const duration = this.duration;
    this.ended = false;
    this.endedHandled = false;
    this.countdownDismissed = false;
    // Explicit Replay starts a fresh session for this source at zero; only
    // the current playback session can release its completed suppression.
    if (this.engineLoad) this.engineLoad.needsRestart = true;
    await api.saveResume(source, 0, duration, session).catch(() => undefined);
    if (!this.sessionCurrent(session, source)) return;
    this.clearCompletionRestart(session, source);
    await this.seekTo(0);
    if (!this.sessionCurrent(session, source)) return;
    await this.writeProp("pause", false, () => this.readPause());
  }

  async togglePause() {
    await this.cyclePause();
  }

  async seekTo(seconds: number) {
    this.filterRestoreToken += 1;
    this.changeIntent(true);
    const target = clamp(seconds, 0, this.duration || seconds);
    // C5.3: a seek the owner makes by hand into a skippable chapter must not
    // be undone by the automatic skip.
    this.manualChapterSeek = this.chapterAt(target);
    this.position = target;
    // A paused file reports no time-pos after this, so offer a skip that is
    // now near (or at) the playhead right away instead of waiting for one.
    this.updateChapterSkip(target);
    this.ended = false;
    this.endedHandled = false;
    const load = this.engineLoad;
    const generation = load?.generation;
    try {
      await mpv("seek", [target, "absolute+exact"]);
      if (!load || load !== this.engineLoad || generation !== load.generation) return;
      load.checks = 8;
      void this.rearm();
    } catch {
      /* seeking before a file is loaded fails quietly */
    }
  }

  private chapterAt(seconds: number): number {
    let found = -1;
    for (let index = 0; index < this.chapters.length; index += 1) {
      if (this.chapters[index].time <= seconds + 0.001) found = index;
      else break;
    }
    return found;
  }

  /** C5.2: the button above the dock offers this chapter's own end. */
  async skipChapter() {
    const hint = this.chapterSkip;
    if (!hint) return;
    const chapter = this.chapters[hint.index];
    if (!chapter) return;
    const target = chapterEndTime(this.chapters, hint.index, this.duration);
    if (target === null) return;
    const from = chapter.time + 0.05;
    // The time-pos watcher clears `chapterSkip` as soon as the new chapter
    // starts, so remember whether this jump was the automatic one.
    const auto = hint.auto === true;
    const word = kindWord(hint.kind);
    this.skippedChapter = hint.index;
    // After an automatic jump the next chapter's own rule still applies.
    this.manualChapterSeek = auto ? -1 : this.chapterAt(target);
    await this.seekToInternal(target);
    if (!auto) return;
    notify(`Skipped ${word}`, {
      ms: 5000,
      action: {
        label: "Undo",
        run: () => {
          this.skippedChapter = -1;
          void this.seekTo(from);
        },
      },
    });
  }

  private async seekToInternal(target: number) {
    this.filterRestoreToken += 1;
    this.changeIntent(true);
    const seconds = clamp(target, 0, this.duration || target);
    this.position = seconds;
    this.ended = false;
    this.endedHandled = false;
    const load = this.engineLoad;
    const generation = load?.generation;
    try {
      await mpv("seek", [seconds, "absolute+exact"]);
      if (!load || load !== this.engineLoad || generation !== load.generation) return;
      load.checks = 8;
      void this.rearm();
    } catch {
      /* nothing loaded */
    }
  }

  /** C5.3: run from the position watcher. */
  private updateChapterSkip(position: number) {
    // A hand seek suppresses the rule for as long as playback stays inside
    // that chapter; a stale `chapter` sample from mpv must not clear it.
    if (this.manualChapterSeek >= 0) {
      const suppressed = this.chapters[this.manualChapterSeek];
      const next = this.chapters[this.manualChapterSeek + 1];
      const left = !suppressed || position < suppressed.time - 0.5 || (next && position >= next.time);
      if (left) this.manualChapterSeek = -1;
    }
    const index = this.chapterAt(position);
    const chapter = this.chapters[index];
    const kind = chapter ? chapterKind(chapter.title) : null;
    if (chapter && kind) {
      const auto =
        autoSkipEnabled(kind, this.settings) &&
        index !== this.manualChapterSeek &&
        index !== this.skippedChapter &&
        !this.dismissedAutoSkips.has(index);
      this.chapterSkip = { index, kind, label: skipLabel(kind), auto: false };
      if (!auto) return;
      // Only at the chapter's own start: a late sample must not jump.
      if (position - chapter.time > 3) return;
      this.chapterSkip = { index, kind, label: skipLabel(kind), auto: true };
      void this.skipChapter();
      return;
    }
    // Not inside a skippable chapter: offer the next one early, while there
    // is still time to jump over it before it starts (or to keep it, when
    // its automatic skip was announced below and then dismissed).
    const upcoming = upcomingSkipChapter(this.chapters, position);
    if (
      !upcoming ||
      upcoming.index === this.manualChapterSeek ||
      upcoming.index === this.skippedChapter ||
      chapterEndTime(this.chapters, upcoming.index, this.duration) === null
    ) {
      this.chapterSkip = null;
      return;
    }
    this.chapterSkip = {
      index: upcoming.index,
      kind: upcoming.kind,
      label: skipLabel(upcoming.kind),
      auto: false,
      upcoming: true,
    };
    // Earlier toast timing: an automatic skip is announced while the lead
    // window is open, not after it has already jumped. "Play it" keeps the
    // chapter; the button above the dock offers the same jump by hand.
    if (
      autoSkipEnabled(upcoming.kind, this.settings) &&
      !this.announcedSkips.has(upcoming.index) &&
      !this.dismissedAutoSkips.has(upcoming.index)
    ) {
      this.announcedSkips.add(upcoming.index);
      const word = kindWord(upcoming.kind);
      const inSeconds = Math.max(1, Math.round(upcoming.chapter.time - position));
      notify(`Skipping ${word} in ${inSeconds} s`, {
        ms: SKIP_LEAD_SECONDS * 1000 + 1500,
        action: {
          label: "Play it",
          run: () => {
            this.dismissedAutoSkips.add(upcoming.index);
          },
        },
      });
    }
  }

  async seekBy(delta: number) {
    if (this.live) return;
    this.filterRestoreToken += 1;
    this.changeIntent(true);
    this.ended = false;
    this.endedHandled = false;
    const load = this.engineLoad;
    const generation = load?.generation;
    try {
      await mpv("seek", [delta, "relative+exact"]);
      if (!load || load !== this.engineLoad || generation !== load.generation) return;
      load.checks = 8;
      void this.rearm();
      if (delta > 0) notify(`+${Math.round(delta)} s`, { ms: 900 });
      else notify(`${Math.round(delta)} s`, { ms: 900 });
    } catch {
      /* no file */
    }
  }

  async seekPercent(percent: number) {
    if (this.duration <= 0) return;
    await this.seekTo((this.duration * percent) / 100);
  }

  async frameStep(direction: 1 | -1) {
    this.changeIntent();
    if (!this.paused) await this.writeProp("pause", true, () => this.readPause());
    try {
      await mpv(direction > 0 ? "frame-step" : "frame-back-step");
    } catch (error) {
      notify(`Frame step: ${this.failureText(error)}`, { tone: "warn", ms: 3000 });
    }
  }

  async setVolume(value: number, persist = true) {
    const next = clamp(value, 0, 200);
    this.volume = next;
    if (next > 0 && this.muted) {
      this.muted = false;
      await this.writeProp("mute", false, () => this.readMute());
    }
    const ok = await this.writeProp("volume", next, () => this.readVolume());
    if (persist && ok) {
      this.settings.volume = next;
      this.persist();
    }
  }

  async changeVolume(delta: number) {
    await this.setVolume(this.volume + delta);
    notify(`Volume ${Math.round(this.volume)}%`, { ms: 900 });
  }

  async toggleMute() {
    const next = !this.muted;
    this.muted = next;
    const ok = await this.writeProp("mute", next, () => this.readMute());
    if (ok) {
      this.settings.muted = next;
      this.persist();
      notify(next ? "Muted" : "Sound on", { ms: 900 });
    }
  }

  async setSpeed(value: number, persist = true) {
    const next = Math.round(clamp(value, 0.25, 4) * 100) / 100;
    this.speed = next;
    const ok = await this.writeProp("speed", next, () => this.readSpeed());
    if (persist && ok) {
      this.settings.speed = next;
      this.persist();
    }
  }

  async changeSpeed(delta: number) {
    await this.setSpeed(this.speed + delta);
    notify(`${this.speed.toFixed(2).replace(/0+$/, "").replace(/\.$/, "")}× speed`, { ms: 1000 });
  }

  async beginHoldSpeed() {
    if (!this.hasFile || this.holdPreviousSpeed !== null) return;
    this.holdPreviousSpeed = this.speed;
    await this.setSpeed(2, false);
  }

  async endHoldSpeed() {
    if (this.holdPreviousSpeed === null) return;
    const previous = this.holdPreviousSpeed;
    this.holdPreviousSpeed = null;
    await this.setSpeed(previous, false);
  }

  async nextChapter() {
    this.changeIntent();
    await mpv("add", ["chapter", 1]).catch(() => undefined);
  }

  async prevChapter() {
    this.changeIntent();
    await mpv("add", ["chapter", -1]).catch(() => undefined);
  }

  async nextFile() {
    const target = nextIndex(this.queueState, false);
    if (target === null) {
      notify("This is the last file in the folder.", { ms: 1800 });
      return;
    }
    await this.playSequential(target);
  }

  async prevFile() {
    if (this.position > 3) {
      await this.seekTo(0);
      return;
    }
    const target = prevIndex(this.queueState);
    if (target === null) {
      notify("This is the first file in the folder.", { ms: 1800 });
      return;
    }
    await this.playSequential(target);
  }

  async playNextNow() {
    const target = nextIndex(this.queueState, false);
    if (target !== null) await this.playSequential(target);
  }

  /** Play the queue entry at this position (the queue panel's Play button). */
  async playQueueIndex(index: number) {
    if (index < 0 || index >= this.queue.length) return;
    await this.playIndex(index);
  }

  /** Add a Library file, unless another disk has taken its folder's place. */
  async enqueueLibraryItem(item: QueueItem, playNext: boolean): Promise<boolean> {
    return await this.enqueueChecked(item, playNext, "library");
  }

  /** Add a listed file, unless `from` says that another disk is there now. */
  async enqueueChecked(item: QueueItem, playNext: boolean, from = "library"): Promise<boolean> {
    return (await this.fileHere(item.path, from)) && this.enqueueItem(item, playNext);
  }

  /** Whether an entry of this disk can be read at its path now. */
  async onSameDisk(path: string, volume?: string): Promise<boolean> {
    return !volume || (await this.diskOf(path)) === volume;
  }

  private async diskOf(path: string): Promise<string | null> {
    if (isStreamUrl(path)) return null;
    return (await api.sourceDisks([path]).catch(() => null))?.[0] ?? null;
  }

  /** Remember in the queue which disk its files are on, so that a file of
   * another disk under the same path is not played in their place later. */
  private async nameDisks() {
    const open = (kind?: string) => !kind || kind === "file";
    const queue = this.queue;
    const paths = queue
      .filter((item) => open(item.kind) && !isStreamUrl(item.path))
      .map((item) => item.path);
    if (!paths.length) return;
    const disks = await api.sourceDisks(paths).catch(() => null);
    if (queue !== this.queue) return;
    const named = new Map(paths.map((path, index) => [path, disks?.[index]]));
    if (![...named.values()].some(Boolean)) return;
    this.setKinds((path, kind) => {
      const disk = open(kind) ? named.get(path) : null;
      return disk ? `disk:${disk}` : kind;
    });
  }

  private setKinds(kindOf: (path: string, kind?: string) => string | undefined, persist = true) {
    this.queue = this.queue.map((item) => ({
      ...item,
      kind: kindOf(item.path, item.kind) as QueueItem["kind"],
    }));
    if (persist) this.syncStoreFromPlayer();
    queueStore.setKinds(kindOf, persist);
  }

  /**
   * Add one video to the play queue, YouTube-style: queued once, at the end
   * or right after the current video. On an empty queue it starts playing,
   * like adding the first video to a YouTube queue does.
   */
  enqueueItem(item: QueueItem, playNext = false): boolean {
    const wasEmpty = this.queue.length === 0;
    const result = insertQueueItem(this.queue, item, this.queueIndex, playNext);
    if (!result.added) {
      notify("Already in the queue.", { ms: 1800 });
      return false;
    }
    this.syncStoreFromPlayer();
    void queueStore.set(result.items.map((entry) => this.queueAddOf(entry)));
    void this.nameDisks();
    if (wasEmpty) {
      void this.playIndex(result.index);
      return true;
    }
    notify(playNext ? `Play next: ${item.name}` : `Added to the queue: ${item.name}`, { ms: 2200 });
    return true;
  }

  /** Queue a pasted link or a file path without playing it straight away. */
  enqueueSource(source: string, playNext = false): boolean {
    const target = source.trim();
    if (!target) return false;
    if (isYouTubeWatchUrl(target)) {
      return this.enqueueItem({ path: target, name: target, duration: null, kind: "yt" }, playNext);
    }
    if (isStreamUrl(target)) {
      return this.enqueueItem(
        { path: target, name: baseName(target) || target, duration: null, kind: "url" },
        playNext,
      );
    }
    return this.enqueueItem(
      { path: target, name: baseName(target) || target, duration: null, kind: "file" },
      playNext,
    );
  }

  /** Queue the video open in the YouTube view, if it is a watch page. */
  queueCurrentYouTube(): boolean {
    if (!this.youtubeOpen || !isYouTubeWatchUrl(this.youtubeUrl)) {
      notify("Open a YouTube video first, then add it to the queue.", { tone: "warn", ms: 2500 });
      return false;
    }
    return this.enqueueItem({
      path: this.youtubeUrl,
      name: this.youtubeTitle || this.youtubeUrl,
      duration: null,
      kind: "yt",
    });
  }

  removeQueueIndex(index: number) {
    if (index < 0 || index >= this.queue.length) return;
    this.syncStoreFromPlayer();
    void queueStore.removeAt(index);
  }

  shuffleUpcoming() {
    if (this.queueIndex < 0 || this.queue.length - this.queueIndex < 3) return;
    this.syncStoreFromPlayer();
    queueStore.setCurrentIndex(this.queueIndex);
    void queueStore.shuffleUpcoming();
  }

  moveQueueIndex(from: number, to: number) {
    if (from === to) return;
    this.syncStoreFromPlayer();
    void queueStore.reorder(from, to);
  }

  /** Move a queued video to right after the current one ("Play next"). */
  playNextQueueIndex(index: number) {
    if (index === this.queueIndex || this.queueIndex < 0) return;
    // Destination in after-removal coordinates (moveToPlayNext's rule):
    // removing an earlier video shifts the current one down by one.
    const to = index < this.queueIndex ? this.queueIndex : this.queueIndex + 1;
    this.syncStoreFromPlayer();
    void queueStore.reorder(index, to);
  }

  clearQueue() {
    const current = this.queueIndex >= 0 ? this.queue[this.queueIndex] : undefined;
    if (current) {
      this.syncStoreFromPlayer();
      void queueStore.set([this.queueAddOf(current)]);
    } else {
      this.queue = [];
      this.queueIndex = -1;
      if (!this.queueHydrated) {
        // The pre-hydration empty state must not overwrite the saved queue.
        this.saveQueueSnapshot();
      } else {
        void queueStore.set([]);
      }
    }
    notify("Queue cleared. Only the playing video is left.", { ms: 1800 });
  }

  sortQueueNaturally() {
    this.syncStoreFromPlayer();
    void queueStore.sortNaturally();
  }

  /** Replace the queue with a loaded list and play its first video. */
  async replaceQueue(items: QueueItem[]) {
    this.failedEntries.clear();
    await queueStore.set(items.map((item) => this.queueAddOf(item)));
    if (items.length) await this.playIndex(0);
  }

  cancelCountdown() {
    this.countdownDismissed = true;
    ui.countdown = null;
    notify("Staying on this file", { ms: 1800 });
  }

  async cycleRepeat() {
    const next = nextRepeat(this.settings.repeat);
    await this.setRepeat(next);
  }

  async setRepeat(repeat: RepeatMode) {
    this.settings.repeat = repeat;
    const ok = await this.writeProp("loop-file", repeat === "one" ? "inf" : "no", async () => {
      const value = (await getProp<string>("loop-file")) ?? "no";
      if (value === "inf") this.settings.repeat = "one";
      else if (this.settings.repeat === "one") this.settings.repeat = "off";
    });
    if (ok) {
      this.persist();
      notify(repeat === "one" ? "Repeat one" : repeat === "all" ? "Repeat all" : "Repeat off", {
        ms: 1200,
      });
    }
  }

  // ---------- A-B loop ----------

  async setABStart() {
    this.abA = this.position;
    const ok = await this.writeProp("ab-loop-a", this.position, async () => {
      const value = await getProp<number>("ab-loop-a", "double");
      this.abA = typeof value === "number" ? value : null;
    });
    if (ok && this.abB !== null && this.abB <= this.position + 0.2) {
      this.abB = null;
      await this.writeProp("ab-loop-b", "no", async () => {
        const value = await getProp<number>("ab-loop-b", "double");
        this.abB = typeof value === "number" ? value : null;
      });
    }
    if (ok) notify(`A at ${formatTime(this.position)}`, { ms: 1200 });
  }

  async setABEnd() {
    if (this.abA === null) {
      notify("Set A first.", { tone: "warn", ms: 1600 });
      return;
    }
    if (this.position <= this.abA + 0.5) {
      notify("B must come after A.", { tone: "warn", ms: 1600 });
      return;
    }
    this.abB = this.position;
    const ok = await this.writeProp("ab-loop-b", this.position, async () => {
      const value = await getProp<number>("ab-loop-b", "double");
      this.abB = typeof value === "number" ? value : null;
    });
    if (ok) notify(`Looping ${formatTime(this.abA)} – ${formatTime(this.position)}`, { ms: 1500 });
  }

  async clearAB() {
    this.abA = null;
    this.abB = null;
    const readA = async () => {
      const value = await getProp<number>("ab-loop-a", "double");
      this.abA = typeof value === "number" ? value : null;
    };
    const readB = async () => {
      const value = await getProp<number>("ab-loop-b", "double");
      this.abB = typeof value === "number" ? value : null;
    };
    await this.writeProp("ab-loop-a", "no", readA);
    await this.writeProp("ab-loop-b", "no", readB);
    notify("A–B loop cleared", { ms: 1200 });
  }

  // ---------- tracks ----------

  async toggleSubtitles() {
    if (this.selectedSubtitle) {
      await this.setSubtitleTrack("no");
      return;
    }
    let wanted = this.subtitleTracks.find((track) => track.id === this.subtitleRestore);
    let picked = false;
    if (!wanted) {
      // A carried Off left this file's saved choice unused.
      const session = this.playbackSession;
      let revision = this.subtitleRevision;
      const stale = () => session !== this.playbackSession || revision !== this.subtitleRevision;
      const choice = await subtitleChoice(this.subtitleStorageKey, this.subtitleTracks,
        (path, disk) => this.onSameDisk(path, disk));
      if (stale()) return;
      wanted = this.carriedTrack(choice);
      if (!wanted && typeof choice === "string" && choice !== "no") {
        revision = ++this.subtitleRevision;
        const intent = this.subtitleIntent;
        // Set before the write, so a Next during it still carries this choice.
        this.subtitleIntent = true;
        const added = await mpv("sub-add", [choice, "select"]).then(() => true, () => false);
        if (!added && revision === this.subtitleRevision) this.subtitleIntent = intent;
        if (stale()) return;
        const listed = await this.refreshTracks();
        if (stale()) return;
        const sidecar = listed.find((track) => added && track.type === "sub" && track.selected && track.external);
        wanted = sidecar ?? this.carriedTrack(null);
        picked = !!sidecar && !this.subtitleLang;
      } else if (!wanted) {
        wanted = this.subtitleTracks.find((track) => track.id === choice);
        // Like a restored one, a saved track is a pick when no language is carried.
        picked = !!wanted && !this.subtitleLang;
      }
    }
    const target = subtitleTrackToRestore(wanted?.id ?? null, this.subtitleTracks);
    if (target === null) {
      notify("No subtitles in this file.", { tone: "warn", ms: 1800 });
      return;
    }
    await this.setSubtitleTrack(target, picked);
  }

  /** `picked` is false for a plain toggle, which keeps the picked language. */
  async setSubtitleTrack(id: number | "no", picked = true) {
    const session = this.playbackSession;
    const revision = ++this.subtitleRevision;
    const track = this.subtitleTracks.find(t => t.id === id);
    const previous = this.subtitleCarry();
    // Every Off counts, or a toggle could bring back an older track than the last one on.
    if (id === "no" && this.selectedSubtitle) this.subtitleRestore = this.selectedSubtitle.id;
    // Set before the write, so a Next during it still carries this choice.
    if (id === "no" || track) this.subtitleIntent = !!track;
    if (track?.lang && picked) this.subtitleLang = track.lang;
    const ok = await this.writeProp("sid", id === "no" ? "no" : id, async () => {
      // Also after a Next, which carried the refused choice; a newer choice or
      // a file opened directly has its own intent.
      if (revision === this.subtitleRevision && this.subtitleIntent === !!track) {
        this.subtitleIntent = previous.intent;
        if (track?.lang && picked) this.subtitleLang = previous.lang;
      }
      await this.refreshTracks(session);
    });
    if (session !== this.playbackSession || revision !== this.subtitleRevision) return;
    if (ok && (id === "no" || track)) await this.saveSubtitleChoice(track ?? null, picked);
    await new Promise((resolve) => setTimeout(resolve, 120));
    if (session !== this.playbackSession || revision !== this.subtitleRevision) return;
    await this.refreshTracks();
    if (session !== this.playbackSession || revision !== this.subtitleRevision) return;
    if (ok && id === "no") notify("Subtitles off", { ms: 1000 });
    if (ok && id !== "no") await this.restoreTimingForPair();
  }

  /**
   * A new file starts with plain subtitle timing: the reset goes to mpv
   * before anything else reads it, and the pair saved for this video +
   * subtitle comes back only when a subtitle track is showing. The token
   * makes a fast A→B switch safe: an older load's late reply writes nothing.
   */
  private async resetTimingForNewFile() {
    const token = ++this.timingToken;
    const session = this.playbackSession;
    try {
      // The page's own property write refuses `sub-speed`; the engine command
      // clears both values in one step, like the restore writes them.
      const answer = await api.timingReset();
      if (this.timingToken !== token) return;
      this.subDelay = answer.delay;
      this.subSpeed = answer.speed;
    } catch {
      if (this.timingToken !== token) return;
      this.subDelay = 0;
      this.subSpeed = 1;
    }
    // A stream has no remembered pair, and a file with no subtitle tracks
    // has nothing to wait for either.
    if (!isLocalMediaPath(this.path)) return;
    if (!this.subtitleTracks.length) return;
    if (this.selectedSubtitle) {
      await this.restoreTimingForPair();
      return;
    }
    // The track list can fill in a beat after the load; look again for a
    // while, but only while this load is still the newest one.
    for (let attempt = 0; attempt < 6; attempt += 1) {
      await new Promise((resolve) => setTimeout(resolve, 80));
      if (this.timingToken !== token) return;
      await this.refreshTracks(session);
      if (this.selectedSubtitle) {
        await this.restoreTimingForPair();
        return;
      }
    }
  }

  /** F9.4: put back the timing fix saved for this video + subtitle pair. */
  private async restoreTimingForPair() {
    try {
      const answer = await api.timingRestore();
      if (answer.found) {
        const delay = answer.delay ?? 0;
        const speed = answer.speed ?? 1;
        // Say something only when the fix actually moves the sliders: the
        // file-load restore and a track change hitting the same saved row
        // would otherwise repeat the toast.
        if (
          Math.abs(delay - this.subDelay) > 5e-4 ||
          Math.abs(speed - this.subSpeed) > 5e-4
        ) {
          notify("Remembered subtitle timing restored", { ms: 1800 });
        }
        this.subDelay = delay;
        this.subSpeed = speed;
      }
    } catch {
      /* a missing store never blocks the track change */
    }
  }

  async setAudioTrack(id: number) {
    const session = this.playbackSession;
    await this.writeProp("aid", id, async () => {
      await this.refreshTracks(session);
    });
    await new Promise((resolve) => setTimeout(resolve, 120));
    await this.refreshTracks(session);
  }

  async setSubtitleDelay(seconds: number) {
    const value = Math.round(seconds * 1000) / 1000;
    this.subDelay = value;
    const ok = await this.writeProp("sub-delay", value, () =>
      this.readNumber("sub-delay", (read) => (this.subDelay = read)),
    );
    if (ok) notify(`Subtitles ${formatDelay(value, 100)}`, { ms: 1100 });
  }

  async adjustSubtitleDelay(delta: number) {
    await this.setSubtitleDelay(this.subDelay + delta);
  }

  async setAudioDelay(seconds: number) {
    const value = Math.round(seconds * 1000) / 1000;
    this.audioDelay = value;
    const ok = await this.writeProp("audio-delay", value, () =>
      this.readNumber("audio-delay", (read) => (this.audioDelay = read)),
    );
    if (ok) notify(`Audio ${formatDelay(value, 50)}`, { ms: 1100 });
  }

  async adjustAudioDelay(delta: number) {
    await this.setAudioDelay(this.audioDelay + delta);
  }

  async setAudioOutput(name: string) {
    this.audioDevice = name;
    const before = name;
    const ok = await this.writeProp("audio-device", name || "auto", () =>
      this.readText("audio-device", (read) => (this.audioDevice = read === "auto" ? "" : read)),
    );
    if (ok) {
      const device = this.audioDevices.find((entry) => entry.name === before);
      notify(device ? `Audio on ${device.description}` : "Default audio output", { ms: 1600 });
    }
  }

  async toggleNightMode() {
    this.nightMode = !this.nightMode;
    const wanted = this.nightMode;
    const ok = await this.writeProp("af", wanted ? "dynaudnorm" : "", async () => {
      const af = (await getProp<string>("af")) ?? "";
      this.nightMode = af.includes("dynaudnorm");
    });
    if (ok) notify(wanted ? "Night mode on" : "Night mode off", { ms: 1200 });
  }

  async loadSubtitleFile() {
    try {
      const selected = await openDialog({
        multiple: false,
        title: "Open subtitle",
        filters: [{ name: "Subtitles", extensions: [...SUBTITLE_EXTENSIONS] }],
      });
      if (typeof selected === "string") {
        await this.addSubtitle(selected);
      }
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3000 });
    }
  }

  async addSubtitle(path: string): Promise<boolean> {
    const session = this.playbackSession;
    const revision = ++this.subtitleRevision;
    await api.flushResume().catch(() => undefined);
    if (session !== this.playbackSession || revision !== this.subtitleRevision) return false;
    const before = this.tracks.filter((track) => track.type === "sub").length;
    try {
      await mpv("sub-add", [path, "select"]);
    } catch {
      notify("That file is not a subtitle.", { tone: "warn", ms: 3000 });
      return false;
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
    if (session !== this.playbackSession) return false;
    const subs = (await this.refreshTracks()).filter((track) => track.type === "sub");
    if (session !== this.playbackSession) return false;
    if (subs.length <= before) {
      notify("That file is not a subtitle.", { tone: "warn", ms: 3000 });
      return false;
    } else {
      // Only an external track can be the added one; a file that loaded meanwhile lists its own.
      const added = subs.find((track) => track.selected && track.external);
      if (revision === this.subtitleRevision && added) await this.saveSubtitleChoice(added);
      if (session !== this.playbackSession || revision !== this.subtitleRevision) return true;
      notify(`Subtitle added: ${baseName(path)}`, { ms: 1800 });
      await this.restoreTimingForPair();
      return true;
    }
  }

  // ---------- picture ----------

  async setPicture(patch: Partial<PictureState>) {
    Object.assign(this.picture, patch);
    await this.applyPicture();
  }

  async setCrop(preset: string) {
    this.picture.crop = preset;
    this.picture.autoCrop = false;
    await this.applyPicture();
  }

  async applyPicture() {
    const p = this.picture;
    await this.writeProp("brightness", p.brightness, () =>
      this.readPictureNumber("brightness", (value) => (p.brightness = value)),
    );
    await this.writeProp("contrast", p.contrast, () =>
      this.readPictureNumber("contrast", (value) => (p.contrast = value)),
    );
    await this.writeProp("saturation", p.saturation, () =>
      this.readPictureNumber("saturation", (value) => (p.saturation = value)),
    );
    await this.writeProp("gamma", p.gamma, () =>
      this.readPictureNumber("gamma", (value) => (p.gamma = value)),
    );
    await this.writeProp("video-aspect-override", p.aspect === "auto" ? "no" : p.aspect, async () => {
      const value = (await getProp<string>("video-aspect-override")) ?? "no";
      p.aspect = aspectName(value);
    });
    await this.writeProp("video-rotate", p.rotate, () =>
      this.readNumber("video-rotate", (value) => (p.rotate = value)),
    );
    await this.writeProp("deinterlace", p.deinterlace ? "yes" : "no", () =>
      this.readFlag("deinterlace", (value) => (p.deinterlace = value)),
    );

    if (!p.autoCrop) {
      // An empty string clears a crop; mpv refuses `no` on this property.
      let crop = "";
      if (p.crop !== "none" && /^\d+x\d+/.test(p.crop)) {
        crop = p.crop;
      } else if (p.crop !== "none") {
        const rect = aspectCrop(p.crop, this.videoWidth, this.videoHeight);
        if (rect) crop = `${rect.width}x${rect.height}+${rect.x}+${rect.y}`;
      }
      await this.writeProp("video-crop", crop, () => this.readCrop());
    }
    await this.applyVideoFilters();
  }

  async applyVideoFilters(): Promise<boolean> {
    const session = this.playbackSession;
    const source = this.path;
    const restoreToken = ++this.filterRestoreToken;
    const stillCurrent = () => this.sessionCurrent(session, source);
    const stillActive = () => stillCurrent() && restoreToken === this.filterRestoreToken;
    const filters: string[] = [];
    if (this.picture.flipH) filters.push("hflip");
    if (this.picture.flipV) filters.push("vflip");
    if (this.picture.autoCrop) {
      // `cropdetect` is GPL-only; the LGPL engine has `bbox`, which writes its
      // box as frame metadata under this label.
      filters.push(BBOX_FILTER);
    }
    // A decoder switch while paused can move the picture forward by seconds.
    const wasPaused = this.paused;
    const before = wasPaused ? await getProp<number>("time-pos", "double") : null;
    if (!stillCurrent()) return false;
    if (restoreToken !== this.filterRestoreToken) return true;
    if (filters.length) await this.enableFilterHwdec();
    if (!stillCurrent()) return false;
    if (restoreToken !== this.filterRestoreToken) return true;
    const ok = await this.writeProp("vf", filters.join(","), () => this.readVideoFilters());
    if (!stillCurrent()) return ok;
    if (restoreToken !== this.filterRestoreToken) return true;
    if (!filters.length) await this.restoreHwdec();
    if (!stillCurrent()) return ok;
    if (restoreToken !== this.filterRestoreToken) return true;
    if (wasPaused && before !== null) {
      // The decoder reinit finishes after the property write returns and can
      // move the paused file forward a moment later. Watch for that move and
      // put the picture back where it was, but only while this paused source,
      // session and filter operation are still the current ones.
      for (let attempt = 0; attempt < 12; attempt += 1) {
        await new Promise((resolve) => setTimeout(resolve, 100));
        if (!stillActive()) break;
        const after = await getProp<number>("time-pos", "double");
        if (!stillActive()) break;
        const target = restoreTarget(before, after);
        if (target !== null) {
          await mpv("seek", [target, "absolute+exact"]).catch(() => undefined);
          break;
        }
      }
    }
    return ok;
  }

  async resetPicture() {
    this.picture = {
      brightness: 0,
      contrast: 0,
      saturation: 0,
      gamma: 0,
      aspect: "auto",
      crop: "none",
      rotate: 0,
      flipH: false,
      flipV: false,
      deinterlace: false,
      autoCrop: false,
    };
    await this.applyPicture();
    notify("Picture reset", { ms: 1200 });
  }

  async rotate() {
    const next = (this.picture.rotate + 90) % 360;
    this.picture.rotate = next;
    const ok = await this.writeProp("video-rotate", next, () =>
      this.readNumber("video-rotate", (value) => (this.picture.rotate = value)),
    );
    if (ok) notify(`Rotated ${next}°`, { ms: 1000 });
  }

  async flip(axis: "h" | "v") {
    if (axis === "h") this.picture.flipH = !this.picture.flipH;
    else this.picture.flipV = !this.picture.flipV;
    await this.applyVideoFilters();
  }

  async toggleDeinterlace() {
    this.picture.deinterlace = !this.picture.deinterlace;
    const wanted = this.picture.deinterlace;
    const ok = await this.writeProp("deinterlace", wanted ? "yes" : "no", () =>
      this.readFlag("deinterlace", (value) => (this.picture.deinterlace = value)),
    );
    // The engine deinterlaces the next frame it draws; a paused film has none.
    if (ok && this.paused) await mpv("seek", [0, "relative+exact"]).catch(() => undefined);
    if (ok) notify(wanted ? "Deinterlace on" : "Deinterlace off", { ms: 1100 });
  }

  async startAutoCrop() {
    if (!this.hasFile) return;
    const session = this.playbackSession;
    const source = this.path;
    this.picture.autoCrop = true;
    this.cropSamples = 0;
    this.cropBoxes = [];
    const ok = await this.applyVideoFilters();
    if (!this.sessionCurrent(session, source)) return;
    if (!ok) {
      this.picture.autoCrop = false;
      await this.applyVideoFilters();
      if (!this.sessionCurrent(session, source)) return;
      return;
    }
    notify("Looking for black bars…", { ms: 1600 });
  }

  /**
   * A video filter needs frames in memory. With a native hardware decoder mpv
   * accepts `vf` and never runs it (this hid the crop detection, and Flip H is
   * the same), so filters run in a copy mode; it is dropped when the last
   * filter goes away.
   */
  private async enableFilterHwdec() {
    // Trust the configured property, not `hwdec-current`: after a load the
    // current decoder can still report the old file's mode for a moment.
    const configured = (await getProp<string>("hwdec")) ?? "auto-safe";
    if (this.savedHwdec === null) this.savedHwdec = configured;
    if (configured !== "auto-copy-safe") {
      await this.writeProp("hwdec", "auto-copy-safe");
    }
    for (let attempt = 0; attempt < 10; attempt += 1) {
      const current = (await getProp<string>("hwdec-current")) ?? "";
      if (!current || current === "no" || current.includes("-copy")) return;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }

  private async restoreHwdec() {
    const saved = this.savedHwdec;
    this.savedHwdec = null;
    if (!saved) return;
    await this.writeProp("hwdec", saved);
  }

  private handleStats(stats: LiveStats) {
    this.stats = stats;
    if (!this.picture.autoCrop) return;
    if (stats.cropW !== null && stats.cropH !== null && stats.cropX !== null && stats.cropY !== null) {
      this.cropBoxes.push({
        x: stats.cropX,
        y: stats.cropY,
        w: stats.cropW,
        h: stats.cropH,
      });
    }
    this.cropSamples += 1;
    // Several samples: a dark scene can shrink the box on one frame.
    if (this.cropBoxes.length >= 3 || this.cropSamples >= 7) {
      void this.finishAutoCrop(this.cropBoxes.length ? bboxRect(this.cropBoxes) : null);
    }
  }

  private async finishAutoCrop(rect: ReturnType<typeof bboxRect>) {
    if (!this.picture.autoCrop) return;
    const session = this.playbackSession;
    const source = this.path;
    this.picture.autoCrop = false;
    this.cropBoxes = [];
    const width = this.videoWidth || this.stats?.width || 0;
    const height = this.videoHeight || this.stats?.height || 0;
    if (rect && isUsefulCrop(rect, width, height)) {
      this.picture.crop = cropToVideoCrop(rect);
      await this.applyPicture();
      if (!this.sessionCurrent(session, source)) return;
      notify(`Black bars removed (${this.picture.crop})`, { tone: "ok", ms: 2200 });
    } else {
      await this.applyVideoFilters();
      if (!this.sessionCurrent(session, source)) return;
      notify("No black bars found", { ms: 1800 });
    }
  }

  // ---------- subtitles style ----------

  async applySubtitleStyle() {
    const props = subtitleProperties(this.settings.subtitleStyle);
    for (const [key, value] of Object.entries(props)) {
      await setProp(key, value).catch(() => undefined);
    }
  }

  async setSubtitleStyle(patch: Partial<SubtitleStyle>) {
    Object.assign(this.settings.subtitleStyle, patch);
    await this.applySubtitleStyle();
    this.persist();
  }

  // ---------- history, queue and windows ----------

  async refreshHistory(): Promise<boolean> {
    try {
      this.history = await historyApi.inProgress(20);
      return true;
    } catch {
      // Keep the previous list when verification itself failed; callers can
      // distinguish this from a genuinely empty result.
      return false;
    }
  }

  /**
   * The resume position for a file: the history row is the source of truth
   * (the same row the start-screen tile shows), and Phase 1's resume.json is
   * only a fallback for files played before the history store existed.
   */
  private async resumePositionFor(path: string): Promise<number | null> {
    const fromHistory = await historyApi.resume(path, true).catch(() => null);
    if (fromHistory !== null && fromHistory > 0) return fromHistory;
    return api.getResume(path, true).catch(() => null);
  }

  /** Record the play position; a 5 s throttle keeps the sampler cheap. */
  private noteHistory(position: number, force = false) {
    if (!this.path) return;
    // J3.2: a live stream has no position worth resuming.
    if (this.live) return;
    const stamp = Date.now();
    if (!force && stamp - this.historyStamp < 5000) return;
    this.historyStamp = stamp;
    void historyApi
      .record(
        {
          source: this.path,
          title: this.title || this.name || this.path,
          kind: isStreamUrl(this.path) ? "url" : "file",
          position: Math.max(0, Number.isFinite(position) ? position : 0),
          duration: Number.isFinite(this.duration) ? this.duration : 0,
        },
        this.playbackSession,
      )
      .catch(() => undefined);
  }

  /**
   * Load the persisted queue once, before the first snapshot write. A queue
   * set explicitly in the meantime (e.g. an explicit startup file) wins over
   * the saved one and is written only after this read settles. The load goes
   * through the queue store (r2), so the panel, playback and SQLite share
   * one ordered list; the store adapter applies the loaded rows here.
   */
  async hydrateQueue(): Promise<void> {
    if (this.queueHydrated) return;
    if (!this.queueHydration) {
      this.queueHydration = (async () => {
        try {
          await queueStore.load();
        } catch {
          // No saved queue to restore; explicit writes are still allowed.
        } finally {
          this.queueHydrated = true;
          this.queueHydration = null;
          if (this.deferredQueue) {
            // An explicit queue was set before the read settled: it wins
            // over the saved one the store just applied, and the pending
            // snapshot below writes it back.
            const deferred = this.deferredQueue;
            this.deferredQueue = null;
            this.queue = deferred.items;
            this.queueIndex = deferred.index;
          } else if (!this.path) {
            // Nothing is playing at boot: the saved queue is a list to play
            // from, not a current selection (the store's load defaults its
            // currentIndex to the first entry).
            this.queueIndex = -1;
            // Without a disk they were saved by an older version. The disk at
            // the path now may be another one: only a tracked folder can tell.
            this.setKinds(
              (path, kind) => ((!kind || kind === "file") && !isStreamUrl(path) ? "library" : kind),
              false,
            );
          }
          if (this.queueSnapshotPending) {
            this.queueSnapshotPending = false;
            this.saveQueueSnapshot();
          }
        }
      })();
    }
    return this.queueHydration;
  }

  /** Ensure the queue store mirrors the live list before a store edit, so
   * edits operate on the list the panel shows even when the queue was set
   * directly (a startup file, a test) before hydration read the saved one. */
  private syncStoreFromPlayer() {
    const entries = queueStore.state.entries;
    const same =
      entries.length === this.queue.length &&
      entries.every(
        (entry, index) =>
          entry.source === this.queue[index].path && entry.title === this.queue[index].name,
      );
    if (!same) queueStore.replaceFromPlayback(this.queue, this.queueIndex);
  }

  private queueAddOf(item: QueueItem): QueueAdd {
    const add: QueueAdd = { source: item.path, title: item.name };
    if (item.kind) add.kind = item.kind;
    if (item.duration !== undefined && item.duration !== null) add.duration = item.duration;
    return add;
  }

  /** Mirror the in-memory queue into SQLite via the queue store, so the
   * saved queue survives a restart and a failed save rolls this list back
   * to the last persisted order (r2 store semantics). */
  private saveQueueSnapshot() {
    if (!this.queueHydrated) {
      // Before hydration an empty queue is the initial state, not a choice:
      // never write it over the saved queue. A non-empty explicit queue is
      // deferred until the saved queue has been read (see hydrateQueue).
      if (this.queue.length) {
        this.queueSnapshotPending = true;
        this.deferredQueue = { items: this.queue, index: this.queueIndex };
      }
      void this.hydrateQueue();
      return;
    }
    if (this.queue.length) {
      queueStore.replaceFromPlayback(this.queue, this.queueIndex);
    } else {
      // replaceFromPlayback does not persist an empty list (the home screen
      // clears playback without erasing storage), so an explicit clear
      // goes through set() to persist the empty queue.
      void queueStore.set([]);
    }
  }

  /** Playback kind for a store entry: rows saved before kind/duration were
   * persisted carry an empty kind, so infer it from the source the way the
   * pre-r2 hydration did. */
  private storeEntryKind(entry: QueueStoreEntry): QueueItem["kind"] {
    if (entry.kind) return entry.kind as QueueItem["kind"];
    if (isYouTubeWatchUrl(entry.source)) return "yt";
    if (isStreamUrl(entry.source)) return "url";
    return entry.kind as QueueItem["kind"];
  }

  /** Apply the queue store's order/current occurrence to the live playback list. */
  applyStoreQueue(entries: QueueStoreEntry[], index: number) {
    this.queue = entries.map((entry) => ({
      path: entry.source,
      name: entry.title || entry.source,
      duration: entry.duration ?? null,
      kind: this.storeEntryKind(entry),
    }));
    this.queueIndex = index;
    if (this.queueHydrated) void this.nameDisks();
    // A queue edit (or its rollback) changes which entry follows the current
    // one, so an already visible countdown must update immediately.
    this.updateCountdown();
  }

  /** Play one queue-panel occurrence in the existing list, never rebuilding siblings. */
  async playStoreQueue(index: number, entries: QueueStoreEntry[]) {
    const same =
      this.queue.length === entries.length &&
      this.queue.every(
        (item, position) =>
          item.path === entries[position].source &&
          item.name === entries[position].title &&
          item.kind === entries[position].kind,
      );
    if (!same) {
      this.queue = entries.map((entry) => ({
        path: entry.source,
        name: entry.title || entry.source,
        duration: entry.duration ?? null,
        kind: this.storeEntryKind(entry),
      }));
      this.folder = null;
      this.failedEntries.clear();
    }
    await this.playIndex(index);
  }

  async toggleMiniPlayer(force?: boolean) {
    const on = force ?? !ui.mini;
    const win = getCurrentWindow();
    try {
      if (on) {
        const physical = await win.innerSize();
        const scale = await win.scaleFactor();
        this.miniRestore = {
          width: Math.round(physical.width / scale),
          height: Math.round(physical.height / scale),
          top: this.settings.alwaysOnTop !== "off",
        };
        if (!this.miniRestore.top) await win.setAlwaysOnTop(true);
        await win.setSize(new LogicalSize(420, 236));
        ui.mini = true;
        if (this.youtubeOpen) {
          const applied = await api.youtubeMini(true).catch(() => false);
          await this.layoutYoutube();
          if (!applied) {
            notify("YouTube's player did not switch to the small look; its page is shown as it is.", { ms: 3000 });
          }
        }
      } else {
        const restore = this.miniRestore;
        if (this.youtubeOpen) await api.youtubeMini(false).catch(() => undefined);
        if (restore) {
          await win.setSize(new LogicalSize(restore.width, restore.height));
          if (!restore.top) await win.setAlwaysOnTop(false);
        }
        ui.mini = false;
        this.miniRestore = null;
        if (this.youtubeOpen) await this.layoutYoutube();
      }
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  /** Put the native YouTube view below the player's 44 px top strip. */
  async layoutYoutube() {
    if (!this.youtubeOpen) return;
    const strip = ui.mini || this.youtubeFullscreen ? 0 : 44;
    const width = window.innerWidth;
    const height = Math.max(1, window.innerHeight - strip);
    await api.youtubeBounds(0, strip, width, height).catch(() => undefined);
  }

  async setYoutubeFullscreen(on: boolean) {
    if (this.youtubeFullscreen === on) return;
    this.youtubeFullscreen = on;
    try {
      const win = getCurrentWindow();
      await win.setFullscreen(on);
      await new Promise((resolve) => setTimeout(resolve, 120));
      await this.layoutYoutube();
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  async toggleYoutube(url?: string) {
    if (this.youtubeOpen && !url) {
      await this.closeYoutube();
      return;
    }
    try {
      await api.youtubeOpen(url ?? null);
      this.youtubeOpen = true;
      this.youtubeFailed = false;
      // One sound at a time: a playing file pauses when YouTube opens.
      await this.writeProp("pause", true, () => this.readPause()).catch(() => undefined);
      await this.layoutYoutube();
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 4000 });
    }
  }

  async closeYoutube() {
    // Closing the view over a page goes Home. A local file stays paused.
    if (this.currentTrack?.kind === "yt") return this.goHome();
    await this.closeYoutubeView();
  }

  private async closeYoutubeView() {
    await api.youtubeClose().catch(() => undefined);
    this.youtubeOpen = false;
    this.youtubePlaying = false;
  }

  /** Round 7: Home from any state, the YouTube view included. */
  async goHome() {
    // Invalidate the old session and clear its queue once, before any await.
    // A newer open may already be resolving when the engine finishes closing.
    this.ytJob = null;
    this.ytHeights = [];
    this.ytChannel = "";
    this.showStartScreen();
    const session = this.playbackSession;
    if (this.youtubeOpen) await this.closeYoutubeView();
    if (session !== this.playbackSession) return;
    // The regular saves are 5 s apart; a seek just before Home counts too.
    await api.flushResume().catch(() => undefined);
    if (session !== this.playbackSession) return;
    await api.closeFile().catch(() => {
      if (session === this.playbackSession) {
        notify("Could not confirm playback stopped. Audio may still be playing.", { tone: "warn" });
      }
    });
    if (session !== this.playbackSession) return;
    void this.refreshHistory();
  }

  async youtubeRetry() {
    await api.youtubeHistory("reload").catch(() => undefined);
    this.youtubeFailed = false;
  }

  notifyShutdown() {
    notify("Shutting down in 30 seconds", {
      tone: "warn",
      detail: "Cancel keeps the player open.",
      action: { label: "Cancel shutdown", run: () => void api.cancelShutdown() },
      ms: 30000,
    });
  }

  async runAfterPlayback(action: AfterPlaybackAction) {
    if (action === "pause") {
      await this.writeProp("pause", true, () => this.readPause()).catch(() => undefined);
      return;
    }
    const load = this.engineLoad;
    if (!load?.owner || !this.endedHandled || !this.ended || this.settings.afterPlayback !== action) return;
    if (action === "close" || action === "shutdown") {
      try {
        const intent = this.playbackIntent;
        if (await this.intentAck !== true || this.playbackIntent !== intent || this.planning ||
            this.engineLoad !== load || this.settings.afterPlayback !== action) return;
        const accepted = await api.completionAction(load.owner, intent, load.generation ?? 0, action);
        if (accepted !== true || action !== "shutdown") return;
        this.notifyShutdown();
      } catch (error) {
        notify(String(error), { tone: "warn" });
      }
    }
  }

  // ---------- settings ----------

  patchSettings(patch: Partial<Settings>) {
    if (patch.afterPlayback !== undefined && patch.afterPlayback !== this.settings.afterPlayback) this.changeIntent();
    Object.assign(this.settings, patch);
    this.persist();
  }

  persist() {
    this.settingsRevision += 1;
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => {
      this.saveTimer = null;
      void this.flushSettings();
    }, 300);
  }

  /**
   * Send the ordinary preferences as a snapshot. The backend merges them into
   * its latest state and preserves fields owned by native writers (shares,
   * servers, library folders and stamps, update stamp, link type, keymap).
   * When the reply arrives, adopt those authoritative fields; if newer UI
   * changes are already pending, keep the newer page values instead of
   * rolling them back to the snapshot that was sent.
   */
  private async flushSettings() {
    const revision = this.settingsRevision;
    const sequence = ++this.saveSequence;
    const snapshot = JSON.parse(JSON.stringify(this.settings)) as Settings;
    try {
      const saved = await api.saveSettings(snapshot);
      this.applySavedSettings(saved, revision, sequence);
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  private applySavedSettings(saved: Settings | undefined, revision: number, sequence: number) {
    if (!saved || sequence < this.appliedSaveSequence) return;
    this.appliedSaveSequence = sequence;
    if (this.settingsRevision === revision) {
      this.settings = saved;
      this.refreshTheme();
      return;
    }
    // Newer UI edits are pending: keep their ordinary values but still take
    // the authoritative fields the backend owns.
    this.settings.keymap = saved.keymap;
    this.settings.linkTypeEnabled = saved.linkTypeEnabled;
    this.settings.shares = saved.shares;
    this.settings.mediaServers = saved.mediaServers;
    this.settings.librarySources = saved.librarySources;
    this.settings.libraryScanStamps = saved.libraryScanStamps;
    this.settings.lastUpdateCheck = saved.lastUpdateCheck;
  }

  /// H7.3/G4: one setting at a time, written the same way as every other.
  async saveSettings(patch: Partial<Settings>) {
    this.settings = { ...this.settings, ...patch };
    this.persist();
  }

  async setTheme(theme: Settings["theme"]) {
    this.settings.theme = theme;
    this.refreshTheme();
    this.persist();
  }

  async setAccent(accent: string) {
    this.settings.accent = accent;
    this.refreshTheme();
    this.persist();
  }

  /// A6: the page sends the strength name; Rust owns the two mpv values.
  async setAmbientGlow(strength: Settings["ambientGlow"]) {
    this.settings.ambientGlow = strength;
    this.persist();
    try {
      await api.setAmbientGlow(strength);
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  /// D3: the page sends the preset name; Rust owns the shader files.
  async setUpscalePreset(preset: Settings["upscalePreset"]) {
    this.settings.upscalePreset = preset;
    this.persist();
    try {
      await api.setUpscalePreset(preset);
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  setResumeEnabled(enabled: boolean) {
    this.settings.resumeEnabled = enabled;
    this.persist();
  }

  setAutoplayNext(enabled: boolean) {
    this.settings.autoplayNext = enabled;
    if (!enabled) ui.countdown = null;
    this.persist();
  }

  setProgressLine(enabled: boolean) {
    this.settings.progressLine = enabled;
    this.persist();
  }

  setScreenshotIncludeSubs(enabled: boolean) {
    this.settings.screenshotIncludeSubs = enabled;
    this.persist();
  }

  async chooseScreenshotFolder() {
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "Screenshot folder",
      });
      if (typeof selected === "string") {
        this.settings.screenshotDir = selected;
        this.persist();
        notify(`Screenshots go to ${selected}`, { ms: 2200 });
      }
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3000 });
    }
  }

  async setAlwaysOnTopMode(mode: Settings["alwaysOnTop"]) {
    this.settings.alwaysOnTop = mode;
    await this.applyAlwaysOnTop();
    this.persist();
    notify(
      mode === "off" ? "Always on top off" : mode === "always" ? "Always on top" : "On top while playing",
      { ms: 1400 },
    );
  }

  async applyAlwaysOnTop() {
    const mode = this.settings.alwaysOnTop;
    const on = mode === "always" || (mode === "playing" && this.hasFile && !this.paused);
    await api.setAlwaysOnTop(on).catch(() => undefined);
  }

  async toggleBorderless() {
    this.settings.borderless = !this.settings.borderless;
    try {
      await api.setBorderless(this.settings.borderless);
      this.persist();
    } catch (error) {
      this.settings.borderless = !this.settings.borderless;
      notify(String(error), { tone: "warn", ms: 3000 });
    }
  }

  async rebind(action: string, chord: string) {
    try {
      const saved = await api.rebindShortcut(action, chord);
      // Only the backend-owned keymap changes here; pending ordinary UI edits
      // must not be replaced by the rest of the saved settings object.
      this.settings.keymap = saved.keymap;
      ui.captureAction = null;
      notify(chord ? "Shortcut changed" : "Shortcut cleared", { tone: "ok", ms: 1600 });
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3200 });
    }
  }

  async resetShortcuts() {
    try {
      const saved = await api.resetShortcuts();
      this.settings.keymap = saved.keymap;
      notify("Shortcuts reset to defaults", { tone: "ok", ms: 1600 });
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  // ---------- window ----------

  async toggleFullscreen() {
    try {
      const window = getCurrentWindow();
      const next = !(await window.isFullscreen());
      await window.setFullscreen(next);
      ui.fullscreen = next;
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3000 });
    }
  }

  async toggleMaximize() {
    try {
      const window = getCurrentWindow();
      await window.toggleMaximize();
      ui.maximized = await window.isMaximized().catch(() => false);
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3000 });
    }
  }

  async minimize() {
    await getCurrentWindow()
      .minimize()
      .catch((error) => notify(String(error), { tone: "warn", ms: 3000 }));
  }

  async quit() {
    await api.quit().catch(() => undefined);
  }

  async fitWindow() {
    try {
      ui.fullscreen = false;
      await api.fitWindowToVideo();
      notify("Window fitted to the video", { ms: 1400 });
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 2200 });
    }
  }

  async resizeWindow(percent: number) {
    try {
      ui.fullscreen = false;
      await api.resizeWindow(percent);
      notify(`Window ${percent}%`, { ms: 1200 });
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 2200 });
    }
  }

  // ---------- text in the picture (F10.1) ----------

  async openOcr() {
    if (!this.hasFile) return;
    this.ocrOpen = true;
    this.ocrBusy = true;
    this.ocrMessage = "";
    try {
      if (this.ocrLanguages.length === 0) {
        this.ocrLanguages = await api.ocrLanguages();
      }
      const result = await api.ocrPicture(this.ocrLanguage || null);
      this.ocrLines = result.lines ?? [];
      this.ocrWidth = result.width;
      this.ocrHeight = result.height;
      if (this.ocrLines.length === 0) {
        this.ocrMessage = "No text was found in this picture.";
      }
    } catch (error) {
      this.ocrMessage = String(error).replace(/^Error:\s*/, "");
    }
    this.ocrBusy = false;
  }

  closeOcr() {
    this.ocrOpen = false;
    this.ocrLines = [];
    this.ocrMessage = "";
  }

  async setOcrLanguage(tag: string) {
    this.ocrLanguage = tag;
    if (this.ocrOpen) await this.openOcr();
  }

  async copyOcrText(text: string) {
    if (!text) return;
    try {
      const answer = await api.copyOcrText(text);
      notify(answer, { tone: "ok" });
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3200 });
    }
  }

  // ---------- F10.2: picture subtitles to text ----------

  private stopPicturePoll() {
    if (this.picturePoll) clearInterval(this.picturePoll);
    this.picturePoll = null;
  }

  async convertPictureSubtitle(track: Track | null) {
    if (!track || track.type !== "sub") {
      notify("Choose a picture subtitle track first.", { tone: "warn", ms: 2600 });
      return;
    }
    if (!isPictureSubtitle(track)) {
      notify("That subtitle track is already text; nothing to convert.", { tone: "warn", ms: 2800 });
      return;
    }
    if (this.pictureSubs.running) return;
    this.pictureSubs = { running: true, progress: 0, message: "Preparing the picture subtitles…", output: null };
    this.stopPicturePoll();
    this.picturePoll = setInterval(() => {
      void api.pictureSubsStatus().then((status) => {
        this.pictureSubs = status;
        if (!status.running) this.stopPicturePoll();
      }).catch(() => this.stopPicturePoll());
    }, 600);
    try {
      const source = this.path;
      const answer = await api.pictureSubsConvert(
        track.id,
        track.title || track.lang || "Subtitle",
        track.lang || "und",
      );
      this.pictureSubs = {
        running: false,
        progress: 1,
        message: answer.message,
        output: answer.path,
      };
      notify(answer.message, { tone: "ok", ms: 8000 });
      await this.rememberAddedSubtitle(source);
    } catch (error) {
      this.pictureSubs = {
        running: false,
        progress: 0,
        message: String(error).replace(/^Error:\s*/, ""),
        output: null,
      };
      notify(this.pictureSubs.message, { tone: "warn", ms: 6000 });
    } finally {
      this.stopPicturePoll();
    }
  }

  async cancelPictureConversion() {
    try {
      this.pictureSubs = await api.pictureSubsCancel();
    } catch {
      /* the job may have just finished */
    }
    this.stopPicturePoll();
  }

  // ---------- screenshots ----------

  async takeScreenshot(mode: "file" | "clipboard") {
    if (!this.hasFile) return;
    try {
      const result = await api.takeScreenshot(mode, this.settings.screenshotIncludeSubs, fileStamp());
      if (result.copied) {
        notify("Screenshot copied to the clipboard", { tone: "ok" });
      } else {
        this.screenshotPath = result.path ?? "";
        notify(`Screenshot saved: ${result.name}`, {
          tone: "ok",
          action: result.path
            ? { label: "Show in folder", run: () => void this.revealFolder(dirName(result.path!)) }
            : undefined,
        });
      }
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3200 });
    }
  }

  async revealFolder(path: string) {
    try {
      await api.revealPath(path);
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 3200 });
    }
  }

  // ---------- misc ----------

  toggleStats() {
    ui.showStats = !ui.showStats;
    ui.controlsVisible = true;
    if (ui.showStats && !this.hasFile) {
      notify("Media info will fill in once a file is playing.", { ms: 2200 });
    }
  }

  seekToChapter(index: number) {
    const chapter = this.chapters[index];
    if (chapter) void this.seekTo(chapter.time);
  }
}

export const player = new Player();

queueStore.attach({
  replace: (entries, index) => player.applyStoreQueue(entries, index),
  play: (index, entries) => player.playStoreQueue(index, entries),
});
