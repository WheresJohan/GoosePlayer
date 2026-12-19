<script lang="ts">
  import { onMount } from "svelte";
  import { player } from "../lib/player.svelte";

  let winW = $state(innerWidth);
  let winH = $state(innerHeight);
  let selected = $state<Set<number>>(new Set());
  let dragging = $state(false);
  let drag = $state({ x: 0, y: 0, w: 0, h: 0 });
  let dragStart = { x: 0, y: 0 };

  const rect = $derived.by(() => {
    const iw = player.ocrWidth;
    const ih = player.ocrHeight;
    if (!iw || !ih) return { x: 0, y: 0, s: 1 };
    const s = Math.min(winW / iw, winH / ih);
    return { x: (winW - iw * s) / 2, y: (winH - ih * s) / 2, s };
  });

  const boxes = $derived(
    player.ocrLines.map((line) => ({
      text: line.text,
      left: rect.x + line.x * rect.s,
      top: rect.y + line.y * rect.s,
      width: line.w * rect.s,
      height: line.h * rect.s,
    })),
  );

  function updateSize() {
    winW = innerWidth;
    winH = innerHeight;
  }

  function toggle(index: number) {
    const next = new Set(selected);
    if (next.has(index)) next.delete(index);
    else next.add(index);
    selected = next;
  }

  function onPointerDown(event: PointerEvent) {
    if (event.button !== 0) return;
    dragging = true;
    dragStart = { x: event.clientX, y: event.clientY };
    drag = { x: dragStart.x, y: dragStart.y, w: 0, h: 0 };
    selected = new Set();
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function onPointerMove(event: PointerEvent) {
    if (!dragging) return;
    drag = {
      x: Math.min(dragStart.x, event.clientX),
      y: Math.min(dragStart.y, event.clientY),
      w: Math.abs(event.clientX - dragStart.x),
      h: Math.abs(event.clientY - dragStart.y),
    };
  }

  function onPointerUp() {
    if (!dragging) return;
    dragging = false;
    if (drag.w < 4 && drag.h < 4) return;
    const next = new Set<number>();
    boxes.forEach((box, index) => {
      const hit =
        box.left < drag.x + drag.w &&
        box.left + box.width > drag.x &&
        box.top < drag.y + drag.h &&
        box.top + box.height > drag.y;
      if (hit) next.add(index);
    });
    if (next.size > 0) selected = next;
  }

  function selectedText() {
    return boxes
      .filter((_, index) => selected.has(index))
      .map((box) => box.text)
      .join("\n");
  }

  function copySelected() {
    void player.copyOcrText(selectedText());
  }

  function copyAll() {
    void player.copyOcrText(boxes.map((box) => box.text).join("\n"));
  }

  function onKey(event: KeyboardEvent) {
    if (!player.ocrOpen) return;
    if (event.key === "Escape") {
      event.preventDefault();
      player.closeOcr();
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "c" && selected.size > 0) {
      event.preventDefault();
      copySelected();
    }
  }

  onMount(() => {
    window.addEventListener("resize", updateSize);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("resize", updateSize);
      window.removeEventListener("keydown", onKey);
    };
  });
</script>

{#if player.ocrOpen}
  <div
    class="ocr"
    role="dialog"
    aria-label="Text in the picture"
    tabindex="-1"
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
  >
    <div class="boxes">
      {#each boxes as box, index}
        <button
          class="box"
          class:selected={selected.has(index)}
          style="left:{box.left}px;top:{box.top}px;width:{box.width}px;height:{box.height}px"
          tabindex="-1"
          aria-label={box.text}
          onpointerdown={(event) => event.stopPropagation()}
          onclick={(event) => {
            event.stopPropagation();
            toggle(index);
          }}
        ></button>
      {/each}
    </div>
    {#if dragging && (drag.w > 3 || drag.h > 3)}
      <div
        class="drag"
        style="left:{drag.x}px;top:{drag.y}px;width:{drag.w}px;height:{drag.h}px"
      ></div>
    {/if}
    <div class="bar" role="toolbar" tabindex="-1" aria-label="Text in the picture actions" onpointerdown={(event) => event.stopPropagation()}>
      <select
        value={player.ocrLanguage}
        onchange={(event) => void player.setOcrLanguage(event.currentTarget.value)}
        aria-label="Recognition language"
      >
        <option value="">Windows' choice</option>
        {#each player.ocrLanguages as language}
          <option value={language.tag}>{language.name}</option>
        {/each}
      </select>
      <button class="btn small" disabled={selected.size === 0} onclick={copySelected}>Copy</button>
      <button class="btn small" onclick={copyAll}>Copy all</button>
      <button class="btn small" onclick={() => player.closeOcr()}>Close</button>
      {#if player.ocrBusy}<span>Reading the picture…</span>{/if}
      {#if player.ocrMessage}<span class="message">{player.ocrMessage}</span>{/if}
    </div>
  </div>
{/if}

<style>
  /* The overlay takes every click, so the dock below it only hides the picture. */
  :global(.app:has(.ocr) .dock) {
    visibility: hidden;
  }
  .ocr {
    position: fixed;
    inset: 0;
    z-index: 60;
  }
  .boxes {
    position: absolute;
    inset: 0;
  }
  .box {
    position: absolute;
    padding: 0;
    background: rgba(255, 214, 0, 0.14);
    border: 1px solid rgba(255, 214, 0, 0.85);
    border-radius: 3px;
    color: transparent;
    cursor: pointer;
  }
  .box.selected {
    background: rgba(80, 170, 255, 0.35);
    border-color: #50aaff;
  }
  .drag {
    position: absolute;
    border: 1px solid #50aaff;
    background: rgba(80, 170, 255, 0.15);
    pointer-events: none;
  }
  .bar {
    position: absolute;
    left: 50%;
    bottom: 24px;
    transform: translateX(-50%);
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
    width: max-content;
    max-width: 96vw;
    padding: 8px 10px;
    border-radius: 8px;
    background: rgba(20, 20, 20, 0.92);
    color: #eee;
  }
  /* The bar is dark in both themes. */
  .bar select {
    color-scheme: dark;
  }
  .message {
    max-width: 420px;
  }
</style>
