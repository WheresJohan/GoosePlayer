<script lang="ts">
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { PhysicalPosition } from "@tauri-apps/api/dpi";
  import { player } from "./lib/player.svelte";
  import {
    closeDialog,
    closePopover,
    openDialog,
    openPopover,
    toggleDrawer,
    ui,
  } from "./lib/state.svelte";
  import { eventToChord, findAction, isTypingTarget } from "./lib/keymap";
  import { isRepeatableAction, runAction } from "./lib/actions";
  import { formatTime } from "./lib/format";
  import { isPictureSubtitle } from "./lib/subtitles";
  import { fireTimer } from "./lib/sleepTimer";
  import { notify } from "./lib/state.svelte";
  import { api } from "./lib/api";
  import { listen } from "@tauri-apps/api/event";
  import { tapZone, wheelStep, wheelTarget } from "./lib/gestures";
  import { trapFocus } from "./lib/a11y";
  import { HoldState, type HoldSource } from "./lib/hold";
  import { openContextMenu } from "./lib/contextMenu.svelte";
  import { recentMenu } from "./lib/itemMenus";

  import StartScreen from "./components/StartScreen.svelte";
  import TopBar from "./components/TopBar.svelte";
  import Dock from "./components/Dock.svelte";
  import CommandPalette from "./components/CommandPalette.svelte";
  import QuickSettingsDrawer from "./components/QuickSettingsDrawer.svelte";
  import HistoryPanel from "./components/HistoryPanel.svelte";
  import QueuePanel from "./components/QueuePanel.svelte";
  import OcrOverlay from "./components/OcrOverlay.svelte";
  import SleepTimerMenu from "./components/SleepTimerMenu.svelte";
  import FolderBrowser from "./components/FolderBrowser.svelte";
  import LibraryView from "./components/LibraryView.svelte";
  import Toasts from "./components/Toasts.svelte";
  import Countdown from "./components/Countdown.svelte";
  import MediaInfo from "./components/MediaInfo.svelte";
  import Popover from "./components/Popover.svelte";
  import SettingsPanel from "./components/SettingsPanel.svelte";
  import ExportDialog from "./components/ExportDialog.svelte";
  import SubtitlePopover from "./components/SubtitlePopover.svelte";
  import VolumePopover from "./components/VolumePopover.svelte";
  import ChapterPopover from "./components/ChapterPopover.svelte";
  import ShortcutsDialog from "./components/ShortcutsDialog.svelte";
  import GoToTimeDialog from "./components/GoToTimeDialog.svelte";
  import OpenUrlDialog from "./components/OpenUrlDialog.svelte";
  import PlaylistDialog from "./components/PlaylistDialog.svelte";
  import ResizeHandles from "./components/ResizeHandles.svelte";
  import YouTubeBar from "./components/YouTubeBar.svelte";
  import OutsideLinkBar from "./components/OutsideLinkBar.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";

  let hideTimer: ReturnType<typeof setTimeout> | null = null;
  let clickTimer: ReturnType<typeof setTimeout> | null = null;
  const hold = new HoldState();
  let holdChord: string | null = null;
  // Screen coordinates, not client ones: once the window is moved under the
  // pointer, client coordinates stop changing, so only screenX/screenY keep
  // tracking the hand for the rest of the drag.
  let pointerStart: { x: number; y: number } | null = null;
  let dragOrigin: { x: number; y: number } | null = null;
  let dragScale = 1;
  let dragging = false;
  let suppressClick = false;
  let clock = $state(Date.now());

  // Recent-video thumbnails: one frame per local continue-watching tile,
  // grabbed by the thumbnail engine at the resume point (or a tenth in
  // when there is no point yet) and cached there by file identity.
  let recentThumbs = $state<Record<string, string>>({});
  const recentThumbRequested = new Set<string>();
  // One path can be listed once for each disk it was played from.
  const tileId = (entry: { source: string; volume?: string }) =>
    entry.volume ? `${entry.source}|${entry.volume}` : entry.source;
  $effect(() => {
    for (const entry of player.history) {
      if (entry.kind === "url" || entry.source.includes("://")) continue;
      const id = tileId(entry);
      if (recentThumbRequested.has(id)) continue;
      recentThumbRequested.add(id);
      const at =
        entry.duration > 0
          ? entry.position > 0
            ? Math.min(entry.position, entry.duration * 0.9)
            : entry.duration * 0.1
          : entry.position;
      void player
        .onSameDisk(entry.source, entry.volume)
        .then((same) => (same ? api.thumbAt(entry.source, at) : ""))
        .then((url) => {
          if (url) recentThumbs = { ...recentThumbs, [id]: url };
        })
        .catch(() => undefined);
    }
  });

  const startItems = $derived(
    player.history.map((entry) => ({
      id: tileId(entry),
      title: entry.title || entry.source,
      progress: entry.duration > 0 ? Math.min(1, Math.max(0, entry.position / entry.duration)) : 0,
      positionLabel: entry.duration > 0 ? `${formatTime(entry.position)} of ${formatTime(entry.duration)}` : "",
      sublabel: entry.kind === "url" ? "Link" : "File",
      backdrop: recentThumbs[tileId(entry)] ?? "",
    })),
  );

  const paletteCommands = $derived([
    ...player.settings.keymap.map((binding) => ({
      id: binding.action,
      title: binding.label,
      group: binding.group,
      shortcut: binding.chords[0] ?? "",
      enabled: binding.chords.length > 0,
    })),
    { id: "app-mini", title: "Toggle mini player", group: "Window", keywords: ["compact", "small"], shortcut: "Ctrl+Shift+M" },
    { id: "app-queue", title: "Play queue", group: "View", keywords: ["playlist", "reorder", "save"], shortcut: "Ctrl+Shift+Q" },
    { id: "app-history", title: "Play history", group: "View", keywords: ["recent", "continue"], shortcut: "Ctrl+H" },
    { id: "app-folders", title: "Folders", group: "App", keywords: ["browse", "files", "folder", "shares"] },
    { id: "app-library", title: "Library", group: "App", keywords: ["films", "series", "posters", "tmdb", "collection"] },
    { id: "app-sleep", title: "Sleep timer", group: "Playback", keywords: ["timer", "shutdown", "after"], shortcut: "Ctrl+Shift+T" },
    { id: "app-youtube", title: "YouTube", group: "App", keywords: ["online", "browse", "video"], shortcut: "Ctrl+Y" },
    { id: "app-glow", title: "Ambient glow", group: "Picture", keywords: ["glow", "border", "blur", "bars"] },
    { id: "app-upscale", title: "Upscaling preset", group: "Picture", keywords: ["sharpen", "fsr", "anime4k", "scale"] },
    { id: "app-find-subs", title: "Find subtitles", group: "Subtitles", keywords: ["opensubtitles", "download", "search"], shortcut: "Shift+S" },
    { id: "app-fix-timing", title: "Fix subtitle timing", group: "Subtitles", keywords: ["sync", "shift", "delay", "match"] },
    { id: "app-convert-subs", title: "Convert picture subtitles to text", group: "Subtitles", keywords: ["ocr", "pgs", "vobsub", "dvb", "image", "text"] },
    { id: "app-export", title: "Export clip…", group: "Video", keywords: ["save", "gif", "mp4", "webm", "clip"], shortcut: "Shift+E" },
  ]);

  function runPaletteCommand(id: string) {
    if (id === "app-mini") {
      void player.toggleMiniPlayer();
      return;
    }
    if (id === "app-queue") {
      openDialog("queue");
      return;
    }
    if (id === "app-history") {
      openDialog("history");
      return;
    }
    if (id === "app-folders") {
      openDialog("folders");
      return;
    }
    if (id === "app-library") {
      openDialog("library");
      return;
    }
    if (id === "app-sleep") {
      openDialog("sleep");
      return;
    }
    if (id === "app-youtube") {
      void player.toggleYoutube();
      return;
    }
    if (id === "app-export") {
      openDialog("export");
      return;
    }
    if (id === "app-fix-timing") {
      toggleDrawer(true);
      window.dispatchEvent(new CustomEvent("gp:fix-timing"));
      return;
    }
    if (id === "app-convert-subs") {
      const track =
        player.selectedSubtitle && isPictureSubtitle(player.selectedSubtitle)
          ? player.selectedSubtitle
          : (player.subtitleTracks.find((candidate) => isPictureSubtitle(candidate)) ?? null);
      void player.convertPictureSubtitle(track);
      return;
    }
    if (id === "app-find-subs") {
      ui.findSubtitlesPending = true;
      toggleDrawer(true);
      window.dispatchEvent(new CustomEvent("gp:find-subtitles"));
      return;
    }
    if (id === "app-upscale") {
      const names = { off: "Off", sharpen: "Sharpen", fsr: "FSR", anime4k: "Anime4K" };
      const order = Object.keys(names) as (keyof typeof names)[];
      const next = order[(order.indexOf(player.settings.upscalePreset) + 1) % order.length];
      void player.setUpscalePreset(next);
      notify(next === "off" ? "Upscaling off" : `Upscaling: ${names[next]}`, { ms: 2500 });
      return;
    }
    if (id === "app-glow") {
      const order = ["off", "soft", "medium", "strong"] as const;
      const next = order[(order.indexOf(player.settings.ambientGlow) + 1) % order.length];
      void player.setAmbientGlow(next);
      notify(next === "off" ? "Ambient glow off" : `Ambient glow: ${next}`, { ms: 2500 });
      return;
    }
    const binding = player.settings.keymap.find((entry) => entry.action === id);
    runAction(id, binding?.chords[0] ?? "");
  }

  $effect(() => {
    if (player.sleep.status !== "running") return;
    clock = Date.now();
    const tick = setInterval(() => {
      clock = Date.now();
    }, 500);
    return () => clearInterval(tick);
  });

  // The deadline is enforced in Rust so a hidden window cannot delay it; this
  // only mirrors the running state so cancelling or restarting re-arms it.
  $effect(() => {
    const timer = player.sleep;
    if (timer.status === "running" && timer.endsAt !== null) {
      void api.sleepStart(timer.endsAt, timer.action).catch(() => undefined);
    } else {
      void api.sleepCancel().catch(() => undefined);
    }
  });

  function isUi(target: EventTarget | null): boolean {
    return Boolean((target as HTMLElement | null)?.closest?.("[data-ui]"));
  }

  function poke() {
    ui.controlsVisible = true;
    if (ui.pinned) return;
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (!ui.popover && !ui.dialog && !ui.dockHovered && player.hasFile && !player.youtubeOpen) {
        ui.controlsVisible = false;
      }
    }, 2000);
  }

  function onDockHover(over: boolean) {
    ui.dockHovered = over;
    if (over) {
      ui.controlsVisible = true;
      if (hideTimer) clearTimeout(hideTimer);
    } else {
      poke();
    }
  }

  function onKeyDown(event: KeyboardEvent) {
    // Native buttons in toasts own Enter/Space even when bound to playback.
    if ((event.key === " " || event.key === "Enter") &&
        (event.target as HTMLElement | null)?.closest?.(".toast button")) return;

    if (ui.captureAction) {
      event.preventDefault();
      if (event.key === "Escape") {
        ui.captureAction = null;
        return;
      }
      const chord = eventToChord(event);
      if (chord) {
        const action = ui.captureAction;
        void player.rebind(action, chord);
      }
      return;
    }

    if (ui.dialog) {
      if (event.key === "Escape") closeDialog();
      return;
    }

    if (isTypingTarget(event.target)) return;

    // Space belongs to the focused control of an open popover or dialog; on
    // the dock and top bar it stays play / pause (handled below).
    if (event.key === " " && popoverControl(event.target)) return;

    if (event.key === "Escape") {
      if (ui.drawer) {
        toggleDrawer(false);
        return;
      }
      if (ui.popover) {
        closePopover();
        return;
      }
      if (ui.showStats) {
        ui.showStats = false;
        return;
      }
      if (ui.fullscreen) {
        void player.toggleFullscreen();
        return;
      }
      return;
    }

    const chord = eventToChord(event);
    if (!chord) return;
    const action = findAction(player.settings.keymap, chord);
    if (!action) return;

    poke();

    if (action === "hold-2x") {
      event.preventDefault();
      if (!event.repeat && hold.begin("key")) {
        holdChord = chord;
        void player.beginHoldSpeed();
      }
      return;
    }

    if (event.repeat && !isRepeatableAction(action)) {
      event.preventDefault();
      return;
    }

    event.preventDefault();
    runAction(action, chord);
  }

  function onKeyUp(event: KeyboardEvent) {
    if (hold.active !== "key" || !holdChord) return;
    const base =
      event.key === " "
        ? "Space"
        : event.key.length === 1
          ? /[a-z]/i.test(event.key)
            ? event.key.toUpperCase()
            : event.key
          : event.key;
    const target = holdChord.split("+").pop();
    if (base === target || eventToChord(event) === holdChord) {
      releaseHold("key");
    }
  }

  function popoverControl(target: EventTarget | null): boolean {
    const element = target as HTMLElement | null;
    const control = element?.closest?.("button, [role='switch'], input, select, textarea");
    if (!control) return false;
    return Boolean(control.closest(".popover, [role='dialog']"));
  }

  function beginHold(source: HoldSource) {
    if (!hold.begin(source)) return;
    void player.beginHoldSpeed();
  }

  function releaseHold(source: HoldSource) {
    if (!hold.release(source)) return;
    holdChord = null;
    void player.endHoldSpeed();
  }

  function endHold() {
    if (!hold.end()) return;
    holdChord = null;
    void player.endHoldSpeed();
  }

  function stagePointerDown(event: PointerEvent) {
    poke();
    if (event.button === 2) {
      event.preventDefault();
      beginHold("mouse");
      return;
    }
    // Mouse back/forward buttons seek, like J and L.
    if (event.button === 3 || event.button === 4) {
      if (!isUi(event.target) && player.hasFile && !player.youtubeOpen) {
        void player.seekBy(event.button === 3 ? -10 : 10);
      }
      return;
    }
    if (event.button !== 0) return;
    if (isUi(event.target) || !player.hasFile) return;
    pointerStart = { x: event.screenX, y: event.screenY };
    dragging = false;
    dragOrigin = null;
    // Moving the window by hand, from the press point: startDragging() only
    // works inside the press itself, by which time a click is already a drag,
    // so the window follows these moves itself past the click threshold.
    if (!ui.fullscreen && !ui.maximized) {
      const win = getCurrentWindow();
      void Promise.all([win.outerPosition(), win.scaleFactor(), win.isMaximized()])
        .then(([position, scale, maximized]) => {
          if (maximized) return;
          dragOrigin = { x: position.x, y: position.y };
          dragScale = scale;
        })
        .catch(() => undefined);
    }
    try {
      (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    } catch {
      /* the stage already fills the window */
    }
  }

  function stagePointerMove(event: PointerEvent) {
    if (!pointerStart) return;
    const dx = event.screenX - pointerStart.x;
    const dy = event.screenY - pointerStart.y;
    if (!dragging && Math.hypot(dx, dy) > 6) {
      dragging = true;
    }
    if (dragging && dragOrigin && !ui.fullscreen && !ui.maximized) {
      void getCurrentWindow()
        .setPosition(
          new PhysicalPosition(Math.round(dragOrigin.x + dx * dragScale), Math.round(dragOrigin.y + dy * dragScale)),
        )
        .catch(() => undefined);
    }
  }

  function stagePointerUp(event: PointerEvent) {
    if (event.button === 2) {
      releaseHold("mouse");
      return;
    }
    if (!pointerStart) return;
    const wasDragging = dragging;
    pointerStart = null;
    dragOrigin = null;
    dragging = false;
    if (wasDragging) {
      suppressClick = true;
      setTimeout(() => {
        suppressClick = false;
      }, 180);
      return;
    }
    if (isUi(event.target) || !player.hasFile) return;
    if (event.pointerType === "touch") {
      suppressClick = true;
      setTimeout(() => {
        suppressClick = false;
      }, 340);
      const zone = tapZone(event.clientX, window.innerWidth);
      if (zone === "back") void player.seekBy(-10);
      else if (zone === "forward") void player.seekBy(10);
      else void player.togglePlay();
    }
  }

  function stageClick(event: MouseEvent) {
    if (suppressClick) {
      suppressClick = false;
      return;
    }
    if (isUi(event.target) || !player.hasFile) return;
    if (event.detail === 2) {
      if (clickTimer) clearTimeout(clickTimer);
      void player.toggleFullscreen();
      return;
    }
    if (clickTimer) clearTimeout(clickTimer);
    clickTimer = setTimeout(() => {
      void player.togglePlay();
    }, 230);
  }

  function onWindowPointerUp(event: PointerEvent) {
    // A right-button release ends a mouse hold even outside the stage. It must
    // not end a key hold, which only its own keyup or a focus loss ends.
    if (event.button === 2) releaseHold("mouse");
  }

  function onPointerCancel() {
    endHold();
  }

  function onWheel(event: WheelEvent) {
    if (!player.hasFile || ui.popover || ui.dialog) return;
    const element = event.target as HTMLElement | null;
    const onTimeline = Boolean(element?.closest?.(".timeline"));
    if (!onTimeline && isUi(event.target)) return;
    const target = wheelTarget({
      pointerX: event.clientX,
      width: window.innerWidth,
      overTimeline: onTimeline,
      hasMedia: player.hasFile,
    });
    if (target === "none") return;
    event.preventDefault();
    const step = wheelStep(event.deltaY, onTimeline && player.settings.invertTimelineWheel);
    if (target === "volume") void player.changeVolume(step * 5);
    else void player.seekBy(step * 5);
  }

  function onPaste(event: ClipboardEvent) {
    if (ui.dialog || isTypingTarget(event.target)) return;
    const text = event.clipboardData?.getData("text")?.trim();
    if (text && /^(https?|rtsp|rtsps|rtmp|rtmps|mms|udp|tcp):\/\//i.test(text)) {
      event.preventDefault();
      void player.openLink(text);
    }
  }

  function resumeRecent(id: string) {
    // Tiles come from the history DB, so resume from there; openPath's
    // Phase 1 resume.json fallback stays for every other entry point.
    const entry = player.history.find((item) => tileId(item) === id);
    void player.openAt(entry?.source ?? id, entry?.position ?? null, entry?.volume);
  }

  function openRecentMenu(event: MouseEvent, id: string) {
    const entry = player.history.find((item) => tileId(item) === id);
    if (!entry) return;
    openContextMenu(
      event,
      entry.title || entry.source,
      recentMenu(entry, event.currentTarget as Element, () => resumeRecent(id)),
    );
  }

  // The web view's own menu (Refresh, Save as, Print) is not the player's.
  // Text fields keep it for cut, copy and paste.
  function onContextMenu(event: MouseEvent) {
    if (!isTypingTarget(event.target)) event.preventDefault();
  }

  onMount(() => {
    void player.boot();
    const wheelHandler = (event: WheelEvent) => onWheel(event);
    window.addEventListener("wheel", wheelHandler, { passive: false });
    const pasteHandler = (event: ClipboardEvent) => onPaste(event);
    window.addEventListener("paste", pasteHandler);
    const resizeHandler = () => void player.layoutYoutube();
    window.addEventListener("resize", resizeHandler);
    let unlistenSleep: (() => void) | undefined = undefined;
    let unlistenYoutubeKey: (() => void) | undefined = undefined;
    let unlistenMediaKey: (() => void) | undefined = undefined;
    let unlistenYoutubeHistory: (() => void) | undefined = undefined;
    void listen<string>("goose:sleep-fired", (event) => {
      player.sleep = fireTimer(player.sleep);
      if (event.payload === "shutdown") {
        player.notifyShutdown();
        return;
      }
      notify(event.payload === "pause" ? "Sleep timer: playback paused" : "Sleep timer finished", { ms: 3000 });
    }).then((off) => {
      unlistenSleep = off;
    });
    // A web view is its own window layer, so its keys arrive from the host.
    void listen<string>("goose:youtube-key", (event) => {
      const action = findAction(player.settings.keymap, event.payload);
      if (action) runAction(action, event.payload);
    }).then((off) => {
      unlistenYoutubeKey = off;
    });
    void listen<string>("goose:media-key", (event) => {
      runAction(event.payload, "");
    }).then((off) => {
      unlistenMediaKey = off;
    });
    void listen<string>("goose:youtube-history", (event) => {
      void api.youtubeHistory(event.payload as "back" | "forward");
    }).then((off) => {
      unlistenYoutubeHistory = off;
    });
    poke();
    return () => {
      window.removeEventListener("wheel", wheelHandler);
      window.removeEventListener("paste", pasteHandler);
      window.removeEventListener("resize", resizeHandler);
      unlistenSleep?.();
      unlistenYoutubeKey?.();
      unlistenMediaKey?.();
      unlistenYoutubeHistory?.();
      if (hideTimer) clearTimeout(hideTimer);
      if (clickTimer) clearTimeout(clickTimer);
    };
  });

  // The player's page cannot draw over the native YouTube view: hide the view
  // while one of the player's overlays is open, show it again afterwards.
  const youtubeCovered = $derived(
    Boolean(
      ui.popover || ui.dialog || ui.drawer || ui.showStats || ui.error || player.youtubeFailed || ui.outside,
    ),
  );
  const youtubeViewShown = $derived(player.youtubeOpen && !youtubeCovered);

  $effect(() => {
    if (!player.youtubeOpen) return;
    void api.youtubeVisible(!youtubeCovered);
  });
</script>

<svelte:window oncontextmenu={onContextMenu} onkeydown={onKeyDown} onkeyup={onKeyUp} onmousemove={poke} onpointerdown={poke} onmousedown={poke} onblur={endHold} onpointerup={onWindowPointerUp} onpointercancel={onPointerCancel} />

{#snippet toasts()}
  <Toasts strip={youtubeViewShown} />
{/snippet}

<div class="app">
  <OutsideLinkBar />
  {#if player.youtubeOpen}
    <YouTubeBar />
    {#if player.youtubeFailed}
      <div class="yt-offline" role="alert">
        <div class="yt-offline-card">
          <strong>YouTube did not load.</strong>
          <p>Check the connection, then try again. Nothing is lost.</p>
          <button class="btn primary" onclick={() => void player.youtubeRetry()}>Try again</button>
          <button class="btn" onclick={() => void player.closeYoutube()}>Back to player</button>
        </div>
      </div>
    {/if}
  {/if}

  {#if !player.hasFile}
    <StartScreen
      items={startItems}
      onresume={resumeRecent}
      onitemmenu={openRecentMenu}
      onopenFile={() => void player.openFileDialog()}
      onopenFolders={() => openDialog("folders")}
      onopenLibrary={() => openDialog("library")}
      onopenLink={() => openDialog("openUrl")}
      onshortcuts={() => openDialog("shortcuts")}
      onsettings={() => openPopover("settings")}
      onyoutube={() => void player.toggleYoutube()}
      onminimize={() => void player.minimize()}
      onmaximize={() => void player.toggleMaximize()}
      onclose={() => void player.quit()}
      {toasts}
    />
  {:else}
    <div
      class="stage"
      class:hide-cursor={!ui.controlsVisible && !ui.popover && !ui.dialog}
      onpointerdown={stagePointerDown}
      onpointermove={stagePointerMove}
      onpointerup={stagePointerUp}
      oncontextmenu={(event) => event.preventDefault()}
      onclick={stageClick}
      role="presentation"
    >
      {#if ui.mini}
        <div class="mini-bar" data-ui data-tauri-drag-region>
          <span class="mini-title" data-tauri-drag-region>{player.title || player.name || "GoosePlayer"}</span>
          <button class="mini-btn" onclick={() => void player.togglePlay()} aria-label={player.paused ? "Play" : "Pause"}>
            {player.paused ? "▶" : "❚❚"}
          </button>
          <button class="mini-btn" onclick={() => void player.toggleMiniPlayer(false)} aria-label="Leave mini player" title="Back to the full window (Ctrl+Shift+M)">
            ⤢
          </button>
        </div>
      {:else if !player.youtubeOpen}
        <!-- While YouTube is open its bar is the top menu: the native view
             starts under that strip, so the player's own top bar would sit
             half under it and half under the YouTube bar. -->
        <TopBar />
      {/if}
      <ResizeHandles />

      {#if player.chapterSkip && !ui.mini}
        <button class="chapter-skip" data-ui onclick={() => void player.skipChapter()}>
          {player.chapterSkip.label}
        </button>
      {/if}

      {#if !ui.mini}
      <Dock
        paused={player.paused}
        position={player.position}
        duration={player.duration}
        live={player.live}
        volume={player.volume}
        muted={player.muted}
        chapters={player.chapters}
        abA={player.abA}
        abB={player.abB}
        subtitleActive={player.selectedSubtitle !== null}
        hasNext={player.hasNext}
        visible={ui.controlsVisible || ui.dockHovered || ui.pinned}
        dockTheme={player.settings.dockTheme}
        dockPosition={player.settings.dockPosition}
        dockOpacity={player.settings.dockOpacity}
        dockScale={player.settings.dockSize}
        onPlay={() => void player.togglePlay()}
        onPrevFile={() => void player.prevFile()}
        onNextFile={() => void player.nextFile()}
        onBack={() => void player.seekBy(-10)}
        onForward={() => void player.seekBy(10)}
        onSeek={(seconds) => void player.seekTo(seconds)}
        onTime={() => openDialog("goTo")}
        onVolume={() => openPopover("volume")}
        onSubtitles={() => openPopover("subtitles")}
        onQueue={() => openDialog("queue")}
        onSettings={() => openPopover("settings")}
        onFullscreen={() => void player.toggleFullscreen()}
        onHover={onDockHover}
      />
      {/if}

      {#if !ui.controlsVisible && player.settings.progressLine}
        <div class="progress-line"><i style:width={`${player.progress * 100}%`}></i></div>
      {/if}

      {#if player.loading}
        <div class="loading" aria-label="Loading"><span class="spinner"></span></div>
      {/if}

      {#if player.ended && !ui.countdown}
        <div class="end-card" data-ui>
          <span class="text">Finished{player.hasNext ? ` · next: ${player.nextName}` : ""}</span>
          {#if player.hasNext}
            <button class="btn primary" onclick={() => void player.playNextNow()}>Play next</button>
          {/if}
          <button class="btn" onclick={() => void player.replay()}>Replay</button>
        </div>
      {/if}

      <Countdown />
      {#if ui.showStats}<MediaInfo />{/if}
    </div>
  {/if}

  {#if ui.popover === "settings"}
    <Popover title="Settings" kind="settings">
      <SettingsPanel />
    </Popover>
  {:else if ui.popover === "subtitles"}
    <SubtitlePopover />
  {:else if ui.popover === "volume"}
    <VolumePopover />
  {:else if ui.popover === "chapters"}
    <ChapterPopover />
  {/if}

  {#if ui.dialog === "export"}
    <ExportDialog />
  {:else if ui.dialog === "shortcuts"}
    <ShortcutsDialog />
  {:else if ui.dialog === "goTo"}
    <GoToTimeDialog />
  {:else if ui.dialog === "openUrl"}
    <OpenUrlDialog />
  {:else if ui.dialog === "playlist"}
    <PlaylistDialog />
  {:else if ui.dialog === "palette"}
    <CommandPalette commands={paletteCommands} open oncommand={runPaletteCommand} onclose={closeDialog} />
  {:else if ui.dialog === "history"}
    <div class="sheet-scrim" role="presentation" onmousedown={(event) => { if (event.target === event.currentTarget) closeDialog(); }}>
      <div class="sheet" role="dialog" aria-label="Play history">
        <HistoryPanel
          onresume={(source, position, volume) => {
            closeDialog();
            void player.openAt(source, position, volume);
          }}
          onclose={closeDialog}
        />
      </div>
    </div>
  {:else if ui.dialog === "queue"}
    <div class="sheet-scrim" role="presentation" onmousedown={(event) => { if (event.target === event.currentTarget) closeDialog(); }}>
      <div class="sheet" role="dialog" aria-modal="true" aria-label="Play queue" use:trapFocus>
        <QueuePanel onclose={closeDialog} />
      </div>
    </div>
  {:else if ui.dialog === "sleep"}
    <SleepTimerMenu bind:timer={player.sleep} now={clock} onclose={closeDialog} />
  {:else if ui.dialog === "folders"}
    <FolderBrowser />
  {:else if ui.dialog === "library"}
    <LibraryView />
  {/if}

  <OcrOverlay />
  <ContextMenu />

  <QuickSettingsDrawer
    open={ui.drawer}
    speed={player.speed}
    audioTracks={player.audioTracks}
    subtitleTracks={player.subtitleTracks}
    selectedAudioId={player.selectedAudio?.id ?? null}
    selectedSubtitleId={player.selectedSubtitle?.id ?? "no"}
    aspect={player.picture.aspect}
    nightMode={player.nightMode}
    theme={player.settings.theme}
    alwaysOnTop={player.settings.alwaysOnTop}
    ambientGlow={player.settings.ambientGlow}
    upscalePreset={player.settings.upscalePreset}
    ytHeights={player.ytHeights}
    ytHeight={player.ytHeight}
    onclose={() => toggleDrawer(false)}
    onSpeedChange={(value) => void player.setSpeed(value)}
    onYtHeight={(value) => void player.setYtHeight(value)}
    onAudioTrackChange={(id) => void player.setAudioTrack(id)}
    onSubtitleTrackChange={(id) => void player.setSubtitleTrack(id)}
    onAspectChange={(value) => void player.setPicture({ aspect: value })}
    onNightModeChange={(value) => {
      if (value !== player.nightMode) void player.toggleNightMode();
    }}
    onThemeChange={(value) => void player.setTheme(value)}
    onAlwaysOnTopChange={(value) => void player.setAlwaysOnTopMode(value)}
    onAmbientGlowChange={(value) => void player.setAmbientGlow(value)}
    onUpscalePresetChange={(value) => void player.setUpscalePreset(value)}
  />

  {#if player.hasFile}{@render toasts()}{/if}

  {#if ui.dropActive}
    <div class="drop-overlay" role="status">
      Drop to play · video, audio, subtitles or a playlist
    </div>
  {/if}

  {#if ui.error}
    <div class="error-banner" role="alert">
      {ui.error}
      <button class="btn small ghost" onclick={() => (ui.error = "")}>Dismiss</button>
    </div>
  {/if}
</div>

<style>
  .stage {
    position: fixed;
    inset: 0;
    /* A press that turns into a window drag must not be cancelled as a scroll. */
    touch-action: none;
  }

  .loading {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    pointer-events: none;
  }

  .spinner {
    width: 44px;
    height: 44px;
    border-radius: 50%;
    border: 4px solid rgba(255, 255, 255, 0.3);
    border-top-color: #fff;
    background: rgba(14, 14, 16, 0.74);
    animation: spin 0.9s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(1turn);
    }
  }

  .mini-bar {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    background: var(--glass, rgba(20, 20, 22, 0.72));
    color: var(--glass-text, #f4f4f5);
    backdrop-filter: blur(18px);
    z-index: 30;
  }

  .mini-title {
    flex: 1;
    min-width: 0;
    font-size: 12.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mini-btn {
    width: 32px;
    height: 32px;
    border: 0;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.14);
    color: inherit;
    font-size: 12px;
    display: grid;
    place-items: center;
  }

  .sheet-scrim {
    position: fixed;
    inset: 0;
    z-index: 75;
    background: rgba(0, 0, 0, 0.5);
    backdrop-filter: blur(2px);
    display: grid;
    place-items: center;
    padding: 24px;
  }

  .sheet {
    width: min(760px, 100%);
    max-height: min(76vh, 720px);
    overflow: auto;
    border-radius: 16px;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.12));
    background: var(--panel, #161618);
    color: var(--text, #f4f4f5);
    box-shadow: 0 28px 90px rgba(0, 0, 0, 0.6);
    padding: 18px;
  }

  .yt-offline {
    position: fixed;
    top: 44px;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 55;
    background: var(--bg, #0f0f10);
    color: var(--text, #f4f4f5);
    display: grid;
    place-items: center;
    padding: 24px;
  }

  .yt-offline-card {
    display: grid;
    gap: 10px;
    justify-items: start;
    max-width: 420px;
  }

  .yt-offline-card p {
    margin: 0 0 4px;
    color: var(--muted, #a7a7b0);
  }
</style>
