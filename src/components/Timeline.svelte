<script lang="ts">
  import { formatTime } from "../lib/format";
  import { player } from "../lib/player.svelte";
  import { api } from "../lib/api";
  import type { Chapter } from "../lib/types";

  let {
    position,
    duration,
    live = false,
    chapters,
    abA,
    abB,
    onseek,
  }: {
    position: number;
    duration: number;
    live?: boolean;
    chapters: Chapter[];
    abA: number | null;
    abB: number | null;
    onseek: (seconds: number) => void;
  } = $props();

  let rail = $state<HTMLDivElement>();
  let dragging = $state(false);
  let hover = $state<{ x: number; time: number } | null>(null);

  const progress = $derived(duration > 0 ? Math.min(Math.max(position / duration, 0), 1) : 0);

  function timeAt(clientX: number): number {
    if (!rail || duration <= 0) return 0;
    const rect = rail.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    const ratio = Math.min(Math.max((clientX - rect.left) / rect.width, 0), 1);
    return ratio * duration;
  }

  function hoverAt(clientX: number) {
    if (!rail || duration <= 0) return;
    const rect = rail.getBoundingClientRect();
    hover = { x: Math.min(Math.max(clientX - rect.left, 14), rect.width - 14), time: timeAt(clientX) };
    queueThumbnail(hover.time);
  }

  function start(event: PointerEvent) {
    if (duration <= 0 || live) return;
    (event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId);
    dragging = true;
    hoverAt(event.clientX);
    onseek(timeAt(event.clientX));
  }

  function move(event: PointerEvent) {
    hoverAt(event.clientX);
    if (dragging) onseek(timeAt(event.clientX));
  }

  function end() {
    dragging = false;
    hover = null;
    thumb = "";
  }

  // C1: one frame from the headless engine, debounced while the pointer moves.
  let thumb = $state("");
  let thumbSeq = 0;
  let thumbTimer: ReturnType<typeof setTimeout> | null = null;

  function queueThumbnail(time: number) {
    if (!player.path || player.path.includes("://")) return;
    const seq = ++thumbSeq;
    if (thumbTimer) clearTimeout(thumbTimer);
    thumbTimer = setTimeout(() => {
      void api
        .thumbAt(player.path, time)
        .then((url) => {
          if (seq === thumbSeq && hover) thumb = url;
        })
        .catch(() => {
          if (seq === thumbSeq) thumb = "";
        });
    }, 140);
  }

  const hoverChapter = $derived.by(() => {
    if (!hover) return "";
    let title = "";
    for (const chapter of chapters) {
      if (chapter.time <= hover.time) title = chapter.title;
      else break;
    }
    return title;
  });

  function keydown(event: KeyboardEvent) {
    if (live) return;
    if (event.key === "Home") {
      event.preventDefault();
      onseek(0);
    } else if (event.key === "End") {
      event.preventDefault();
      onseek(duration);
    }
  }
</script>

<div
  class="timeline"
  class:dragging
  data-ui
  role="slider"
  tabindex="0"
  aria-label="Seek"
  aria-valuemin={0}
  aria-valuemax={Math.max(0, Math.round(duration))}
  aria-valuenow={Math.round(position)}
  aria-valuetext={live ? "Live" : `${formatTime(position)} of ${formatTime(duration)}`}
  onpointerdown={start}
  onpointermove={move}
  onpointerup={end}
  onpointercancel={end}
  onpointerleave={() => {
    if (!dragging) hover = null;
  }}
  onkeydown={keydown}
>
  <div class="track" bind:this={rail}>
    {#if abA !== null && abB !== null && duration > 0}
      <div
        class="ab-range"
        style:left={`${(abA / duration) * 100}%`}
        style:width={`${Math.max(0, (abB - abA) / duration) * 100}%`}
      ></div>
    {/if}
    <div class="fill" style:width={`${progress * 100}%`}></div>
    {#each chapters as chapter, index (index)}
      {#if chapter.time > 0.5 && chapter.time < duration - 0.5}
        <span
          class="chapter-tick"
          style:left={`${(chapter.time / duration) * 100}%`}
          title={chapter.title}
        ></span>
      {/if}
    {/each}
    {#if abA !== null && duration > 0}
      <span class="ab-mark" style:left={`${(abA / duration) * 100}%`} title="A"></span>
    {/if}
    {#if abB !== null && duration > 0}
      <span class="ab-mark" style:left={`${(abB / duration) * 100}%`} title="B"></span>
    {/if}
    <span class="knob" style:left={`${progress * 100}%`}></span>
  </div>
  {#if hover && duration > 0}
    <div class="bubble" style:left={`${hover.x}px`} style:width={`${player.settings.thumbnailSize}px`}>
      {#if thumb}
        <img class="thumb" src={thumb} alt={`Frame at ${formatTime(hover.time)}`} width={player.settings.thumbnailSize} />
      {/if}
      {formatTime(hover.time)}
      {#if hoverChapter}<em>{hoverChapter}</em>{/if}
    </div>
  {/if}
</div>
