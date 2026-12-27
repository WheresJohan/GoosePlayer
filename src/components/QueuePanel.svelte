<script lang="ts">
  /**
   * Play queue panel, in the shape of YouTube's queue: the playing video is
   * marked "Now playing", everything after it is "Up next", and each video
   * can be played now, played next, moved or removed. The panel edits the
   * player's own queue, so the next video, the end-of-file countdown and
   * Save/Load all act on the same list.
   */
  import { onMount } from "svelte";
  import { player } from "../lib/player.svelte";
  import { queueStore } from "../lib/queueStore";
  import { isYouTubeWatchUrl } from "../lib/queue";
  import { formatTime } from "../lib/format";
  import { openContextMenu } from "../lib/contextMenu.svelte";
  import { queueMenu } from "../lib/itemMenus";
  import { isStreamUrl, type QueueItem } from "../lib/types";

  // Playing from the panel goes through the queue index, so the rest of
  // the queue stays queued behind the video that starts. `onplay` is the
  // r2 store-driven contract (the queue store plays the occurrence); when
  // the host does not provide it, the panel plays through the player.
  let { onplay = undefined, onclose = () => undefined }: {
    onplay?: (index: number) => void | Promise<void>;
    onclose?: () => void;
  } = $props();

  let status = $state("");
  let busy = $state(false);
  // r2: a failed queue save rolls the store (and this list, through the
  // player adapter) back and surfaces its error here.
  let storeError = $state("");

  onMount(() =>
    queueStore.subscribe((state) => {
      storeError = state.error ?? "";
    }),
  );

  function kindLabel(item: QueueItem): string {
    if (item.kind === "yt" || isYouTubeWatchUrl(item.path)) return "YouTube";
    if (item.kind === "url" || isStreamUrl(item.path)) return "Link";
    return "Video";
  }

  function playAt(index: number) {
    onclose();
    if (onplay) void onplay(index);
    else void player.playQueueIndex(index);
  }

  // A move or removal rebuilds the rows, so the focused button disappears and
  // the keyboard would leave the dialog. Give the focus back to the same item,
  // or to the row that took its place.
  let listEl = $state<HTMLUListElement | null>(null);
  let focused: { path: string; index: number; button: number } | null = null;

  function rememberFocus(event: FocusEvent) {
    const row = (event.target as HTMLElement).closest<HTMLElement>("[data-index]");
    if (!row) return;
    const index = Number(row.dataset.index);
    const button = Array.from(row.querySelectorAll("button")).indexOf(event.target as HTMLButtonElement);
    focused = { path: player.queue[index].path, index, button };
  }

  $effect(() => {
    const paths = player.queue.map((item) => item.path);
    if (!focused || !listEl || document.activeElement !== document.body) return;
    const { path, index, button } = focused;
    // The nearest one: a file can be queued twice.
    const same = paths.flatMap((other, at) => (other === path ? [at] : []));
    same.sort((a, b) => Math.abs(a - index) - Math.abs(b - index));
    const row = listEl.querySelector(`[data-index="${same[0] ?? Math.min(index, paths.length - 1)}"]`);
    const buttons = Array.from(row?.querySelectorAll("button") ?? []);
    const target = buttons[button]?.disabled === false ? buttons[button] : buttons.find((item) => !item.disabled);
    (target ?? listEl).focus({ preventScroll: true });
  });

  function onKeydown(event: KeyboardEvent, index: number) {
    if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      player.moveQueueIndex(index, event.key === "ArrowUp" ? index - 1 : index + 1);
    }
  }

  // Native file handling in WebView2 can consume HTML drops.
  // Capture internal mouse gestures separately from external files.
  let drag: { id: number; from: number; y: number; queue: QueueItem[] } | null = null;
  let destination = $state(-1);

  function startMove(event: PointerEvent, from: number) {
    if (drag || event.button !== 0 || event.pointerType !== "mouse" ||
        (event.target as Element).closest("button")) return;
    event.preventDefault();
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, from, y: event.clientY, queue: player.queue };
  }

  function trackMove(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.id) return;
    const row = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-index]");
    destination = row && listEl?.contains(row) && Math.abs(event.clientY - drag.y) >= 4
      ? Number(row.dataset.index) : -1;
  }

  function endMove(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.id) return;
    const { from, queue } = drag;
    if (event.type === "pointerup") trackMove(event);
    const to = destination;
    drag = null;
    destination = -1;
    if (event.type === "pointerup" && queue === player.queue && to >= 0 && from !== to) {
      player.moveQueueIndex(from, to);
    }
  }

  function addLink() {
    const source = window.prompt("Paste a video link or file path to queue:");
    if (!source?.trim()) return;
    player.enqueueSource(source);
  }

  async function pickSave() {
    const path = window.prompt("Save queue as .m3u8 file (full path):", "queue.m3u8");
    if (!path) return;
    busy = true;
    try {
      // Export the captured current queue; setAndSave aborts before saving
      // if persisting it fails, so stale saved entries cannot be exported.
      const captured = player.queue.map((item) => ({ source: item.path, title: item.name }));
      const count = await queueStore.setAndSave(captured, path);
      status = `Saved ${count} entries to ${path}`;
    } catch {
      status = queueStore.state.error ?? "Could not save the queue.";
    }
    busy = false;
  }

  async function pickLoad() {
    const path = window.prompt("Open .m3u or .m3u8 playlist (full path):", "");
    if (!path) return;
    busy = true;
    try {
      const count = await queueStore.loadPlaylist(path, true);
      const items: QueueItem[] = queueStore.state.entries.map((entry) => ({
        path: entry.source,
        name: entry.title || entry.source,
        duration: null,
        kind: isYouTubeWatchUrl(entry.source)
          ? "yt"
          : isStreamUrl(entry.source)
            ? "url"
            : "file",
      }));
      onclose();
      void player.replaceQueue(items);
      status = `Loaded ${count} entries`;
    } catch {
      status = queueStore.state.error ?? "Could not load the playlist.";
    }
    busy = false;
  }
</script>

<section class="queue-panel" aria-label="Play queue">
  <header class="queue-header">
    <div>
      <h2>Up next</h2>
      <p class="queue-count">
        {player.queue.length === 0
          ? "Nothing queued"
          : player.queue.length === 1
            ? "1 video"
            : `${player.queue.length} videos`}
      </p>
    </div>
    <button class="btn small ghost" onclick={onclose} aria-label="Close queue panel">Close</button>
  </header>

  {#if status}
    <p class="queue-status" role="status">{status}</p>
  {/if}
  {#if storeError}
    <p class="queue-status error" role="alert">{storeError}</p>
  {/if}

  <div class="button-row" role="group" aria-label="Queue actions">
    <button
      class="btn small"
      onclick={() => player.patchSettings({ autoplayNext: !player.settings.autoplayNext })}
      aria-pressed={player.settings.autoplayNext}
      title="Play the next queued video when this one ends"
    >
      Autoplay {player.settings.autoplayNext ? "on" : "off"}
    </button>
    <button
      class="btn small"
      title="Shuffle upcoming videos"
      disabled={busy || player.queueIndex < 0 || player.queue.length - player.queueIndex < 3}
      onclick={() => player.shuffleUpcoming()}
    >Shuffle</button>
    {#if player.youtubeOpen && isYouTubeWatchUrl(player.youtubeUrl)}
      <button class="btn small" onclick={() => player.queueCurrentYouTube()}>Add this YouTube video</button>
    {/if}
    <button class="btn small" onclick={addLink}>Add link…</button>
    <button class="btn small" onclick={() => player.sortQueueNaturally()} disabled={busy || player.queue.length < 2}>Natural sort</button>
    <button class="btn small" onclick={() => void pickSave()} disabled={busy || player.queue.length === 0}>Save…</button>
    <button class="btn small" onclick={() => void pickLoad()} disabled={busy}>Load…</button>
    <button
      class="btn small ghost"
      onclick={() => player.clearQueue()}
      disabled={busy || player.queue.length === 0 || (player.queue.length === 1 && player.queueIndex === 0)}
    >
      Clear
    </button>
  </div>

  {#if player.queue.length === 0}
    <p class="queue-empty">
      The queue is empty. Open a file or folder to fill it, paste a link with “Add link…”, or
      queue the YouTube video you are watching.
    </p>
  {:else}
    <ul
      class="queue-list"
      role="listbox"
      aria-label="Queue entries"
      tabindex="0"
      bind:this={listEl}
      onfocusin={rememberFocus}
      onkeydown={(event) => {
        const target = event.target as HTMLElement;
        const li = target.closest<HTMLElement>("[data-index]");
        if (li) onKeydown(event, Number(li.dataset.index));
      }}
    >
      {#each player.queue as item, index (item.path + "@" + index)}
        {@const current = index === player.queueIndex}
        <li
          id={`queue-item-${index}`}
          class="queue-item"
          class:current
          class:destination={destination === index}
          role="option"
          aria-selected={current}
          data-index={index}
          aria-label={`Queue item ${index + 1}: ${item.name}. ${current ? "Now playing." : ""} Use Alt plus Up or Down to reorder.`}
          onpointerdown={(event) => startMove(event, index)}
          onpointermove={trackMove}
          onpointerup={endMove}
          onpointercancel={endMove}
          onlostpointercapture={endMove}
          ondblclick={() => playAt(index)}
          oncontextmenu={(event) => openContextMenu(event, item.name, queueMenu(item, index, playAt))}
        >
          <span class="queue-index" aria-hidden="true">{current ? "▶" : index + 1}</span>
          <span class="queue-main">
            <span class="queue-title" title={item.path}>{item.name}</span>
            <span class="queue-sub">
              {#if current}<span class="queue-now">Now playing</span> · {/if}{kindLabel(item)}{#if item.duration != null && item.duration > 0}
                · {formatTime(item.duration)}{/if}
            </span>
          </span>
          <span class="queue-controls" role="group" aria-label={`Actions for ${item.name}`}>
            <button
              class="btn small ghost"
              aria-label={`Play ${item.name} now`}
              title="Play now"
              onclick={() => playAt(index)}
              disabled={current}
            >▶</button>
            <button
              class="btn small ghost"
              aria-label={`Play ${item.name} next`}
              title="Play next"
              onclick={() => player.playNextQueueIndex(index)}
              disabled={current || player.queueIndex < 0}
            >Next</button>
            <button
              class="btn small ghost"
              aria-label={`Move ${item.name} up`}
              onclick={() => player.moveQueueIndex(index, index - 1)}
              disabled={index === 0}
            >↑</button>
            <button
              class="btn small ghost"
              aria-label={`Move ${item.name} down`}
              onclick={() => player.moveQueueIndex(index, index + 1)}
              disabled={index === player.queue.length - 1}
            >↓</button>
            <button
              class="btn small ghost"
              aria-label={`Remove ${item.name} from the queue`}
              title="Remove from queue"
              onclick={() => player.removeQueueIndex(index)}
              disabled={current}
            >×</button>
          </span>
        </li>
      {/each}
    </ul>
    {#if player.queueIndex >= 0 && !player.hasNext}
      <p class="queue-empty">Nothing is queued after this video.</p>
    {/if}
  {/if}

  <p class="queue-hint">Drag an item to reorder, or focus one and press Alt+↑ / Alt+↓. “Next” plays a video right after this one.</p>
</section>

<style>
  .queue-panel {
    padding: 14px;
    color: var(--text);
  }
  .queue-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    margin-bottom: 10px;
  }
  .queue-header h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 650;
  }
  .queue-count {
    margin: 2px 0 0;
    color: var(--muted);
    font-size: 12px;
  }
  .queue-list {
    list-style: none;
    margin: 10px 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .queue-item {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 6px 8px;
    border: 1px solid var(--line);
    border-radius: 9px;
    background: var(--panel-2);
    cursor: grab;
  }
  .queue-item.current {
    border-color: var(--accent);
    background: var(--panel);
  }
  .queue-item.destination,
  .queue-item:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .queue-index {
    color: var(--muted);
    font-size: 12px;
    min-width: 22px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .queue-item.current .queue-index {
    color: var(--accent);
  }
  .queue-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .queue-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
  }
  .queue-sub {
    color: var(--muted);
    font-size: 11.5px;
  }
  .queue-now {
    color: var(--accent);
    font-weight: 650;
  }
  .queue-controls {
    display: flex;
    gap: 2px;
  }
  .queue-status {
    margin: 6px 0;
    color: var(--muted);
    font-size: 12px;
  }
  .queue-status.error {
    color: var(--danger);
  }
  .queue-empty,
  .queue-hint {
    color: var(--muted);
    font-size: 12px;
    line-height: 1.5;
  }
</style>
