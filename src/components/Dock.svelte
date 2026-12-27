<script lang="ts">
  import type { Chapter, DockTheme } from "../lib/types";
  import { formatTime } from "../lib/format";
  import Icon from "./Icon.svelte";
  import Timeline from "./Timeline.svelte";

  interface Props {
    paused: boolean;
    position: number;
    duration: number;
    live?: boolean;
    volume: number;
    muted: boolean;
    chapters: Chapter[];
    abA: number | null;
    abB: number | null;
    subtitleActive: boolean;
    hasNext?: boolean;
    visible: boolean;
    dockTheme?: DockTheme;
    dockPosition?: "bottom" | "top";
    dockOpacity?: number;
    dockScale?: number;
    onPlay: () => void;
    onPrevFile?: () => void;
    onNextFile?: () => void;
    onBack?: () => void;
    onForward?: () => void;
    onSeek: (seconds: number) => void;
    onTime: () => void;
    onVolume: () => void;
    onSubtitles: () => void;
    onQueue?: () => void;
    onSettings: () => void;
    onFullscreen: () => void;
    onHover: (over: boolean) => void;
  }

  let {
    paused,
    position,
    duration,
    live = false,
    volume,
    muted,
    chapters,
    abA,
    abB,
    subtitleActive,
    hasNext = false,
    visible,
    dockTheme = "minimal",
    dockPosition = "bottom",
    dockOpacity = 1,
    dockScale = 1,
    onPlay,
    onPrevFile,
    onNextFile,
    onBack,
    onForward,
    onSeek,
    onTime,
    onVolume,
    onSubtitles,
    onQueue,
    onSettings,
    onFullscreen,
    onHover,
  }: Props = $props();

  // The width the controls need before the last buttons leave the dock; the
  // total time is hidden up to 760px (app.css). A larger size stops there.
  let windowWidth = $state(window.innerWidth);
  const fittingScale = $derived(
    Math.min(dockScale, windowWidth <= 760 ? (windowWidth - 24) / 600 : (windowWidth - 48) / 700),
  );

  const volumeIcon = $derived(muted || volume <= 0 ? "volume-muted" : volume < 55 ? "volume-low" : "volume");
</script>

<svelte:window bind:innerWidth={windowWidth} />

<div class="dock" class:minimal={dockTheme === "minimal"} class:hidden={!visible} class:top={dockPosition === "top"} style={`--dock-opacity:${dockOpacity};--dock-scale:${fittingScale}`} data-ui role="toolbar" tabindex="-1" aria-label="Playback controls" onpointerenter={() => onHover(true)} onpointerleave={() => onHover(false)}>
  {#if onPrevFile}
    <button class="icon-btn" onclick={onPrevFile} aria-label="Previous file" title="Previous file (P)">
      <span class="flip-x"><Icon name="skip" size={20} /></span>
    </button>
  {/if}

  {#if onBack}
    <button class="icon-btn seek-btn" onclick={onBack} disabled={live} aria-label="Back 10 seconds" title="Back 10 seconds (J)">
      <Icon name="reset" size={20} />
      <span class="seek-seconds" aria-hidden="true">10</span>
    </button>
  {/if}

  <button class="play-button" onclick={onPlay} aria-label={paused ? "Play" : "Pause"} title={paused ? "Play (Space)" : "Pause (Space)"}>
    <Icon name={paused ? "play" : "pause"} size={22} />
  </button>

  {#if onForward}
    <button class="icon-btn seek-btn" onclick={onForward} disabled={live} aria-label="Forward 10 seconds" title="Forward 10 seconds (L)">
      <span class="flip-x"><Icon name="reset" size={20} /></span>
      <span class="seek-seconds" aria-hidden="true">10</span>
    </button>
  {/if}

  {#if onNextFile}
    <button class="icon-btn" onclick={onNextFile} disabled={!hasNext} aria-label="Next file" title="Next file (N)">
      <Icon name="skip" size={20} />
    </button>
  {/if}

  <button class="time-btn" onclick={onTime} aria-label={live ? "Live stream" : "Current time and duration. Click to go to a time."} title={live ? "Live" : "Go to time (Ctrl+G)"}>
    {#if live}
      <b>Live</b>
    {:else}
      {formatTime(position)} <span>/ {formatTime(duration)}</span>
    {/if}
  </button>

  <Timeline {position} {duration} {live} {chapters} {abA} {abB} onseek={onSeek} />

  <button class="icon-btn volume-btn" onclick={onVolume} aria-label={muted ? "Unmute" : "Volume"} title="Volume">
    <Icon name={volumeIcon} size={21} />
    {#if muted}<span class="dot"></span>{/if}
  </button>

  <button class="icon-btn sub-btn" class:on={subtitleActive} onclick={onSubtitles} aria-label="Subtitles" title="Subtitles (C)">
    <Icon name="subtitles" size={21} />
    {#if subtitleActive}<span class="dot"></span>{/if}
  </button>

  {#if onQueue}
    <button class="icon-btn" onclick={onQueue} aria-haspopup="dialog" aria-label="Play queue" title="Play queue (Ctrl+Shift+Q)">
      <Icon name="queue" size={21} />
    </button>
  {/if}

  <button class="icon-btn" onclick={onSettings} aria-label="Settings" title="Settings">
    <Icon name="settings" size={21} />
  </button>

  <button class="icon-btn" onclick={onFullscreen} aria-label="Fullscreen" title="Fullscreen (F)">
    <Icon name="fullscreen" size={21} />
  </button>
</div>

<style>
  /* The skip icon points right (next); the previous-file button mirrors it. */
  .flip-x {
    display: inline-flex;
    transform: scaleX(-1);
  }

  .seek-btn {
    position: relative;
  }

  .seek-seconds {
    position: absolute;
    left: 50%;
    top: 58%;
    transform: translate(-50%, -50%);
    font-size: 8px;
    font-weight: 700;
    line-height: 1;
    pointer-events: none;
  }
</style>
