<script lang="ts">
  import type { Chapter } from "../lib/types";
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
    visible: boolean;
    dockPosition?: "bottom" | "top";
    dockOpacity?: number;
    dockScale?: number;
    onPlay: () => void;
    onSeek: (seconds: number) => void;
    onTime: () => void;
    onVolume: () => void;
    onSubtitles: () => void;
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
    visible,
    dockPosition = "bottom",
    dockOpacity = 1,
    dockScale = 1,
    onPlay,
    onSeek,
    onTime,
    onVolume,
    onSubtitles,
    onSettings,
    onFullscreen,
    onHover,
  }: Props = $props();

  const volumeIcon = $derived(muted || volume <= 0 ? "volume-muted" : volume < 55 ? "volume-low" : "volume");
</script>

<div class="dock" class:hidden={!visible} class:top={dockPosition === "top"} style={`--dock-opacity:${dockOpacity};--dock-scale:${dockScale}`} data-ui role="toolbar" tabindex="-1" aria-label="Playback controls" onpointerenter={() => onHover(true)} onpointerleave={() => onHover(false)}>
  <button class="icon-btn play" onclick={onPlay} aria-label={paused ? "Play" : "Pause"} title={paused ? "Play (Space)" : "Pause (Space)"}>
    <Icon name={paused ? "play" : "pause"} size={22} />
  </button>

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

  <button class="icon-btn" onclick={onSettings} aria-label="Settings" title="Settings">
    <Icon name="settings" size={21} />
  </button>

  <button class="icon-btn" onclick={onFullscreen} aria-label="Fullscreen" title="Fullscreen (F)">
    <Icon name="fullscreen" size={21} />
  </button>
</div>
