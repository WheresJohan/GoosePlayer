<script lang="ts">
  /**
   * Play queue panel, in the shape of YouTube's queue: the playing video is
   * marked "Now playing", everything after it is "Up next", and each video
   * can be played now, played next, moved or removed. The panel edits the
   * player's own queue, so the next video, the end-of-file countdown and
   * Save/Load all act on the same list.
   */
  import { onMount, tick, untrack } from "svelte";
  import { api } from "../lib/api";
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

  let entries = $state.raw(queueStore.state.entries);
  onMount(() =>
    queueStore.subscribe((state) => {
      // A direct-open queue may be mirrored by the first edit. Capture its
      // new occurrence ID before the store emits the subsequent move.
      if (focused && focused.uid === undefined) {
        const entry = state.entries[focused.index];
        if (entry && entry.source === player.queue[focused.index]?.path) focused.uid = entry.uid;
      }
      entries = state.entries;
      storeError = state.error ?? "";
    }),
  );

  // The thumbnail engine serves one frame at a time. Skip rows scrolled
  // away before their turn and share results across duplicate occurrences.
  const frames = new Map<string, string>();
  let pending = Promise.resolve();

  // Match playback's disk checks without showing a warning for every offline row.
  async function canPreview(item: QueueItem) {
    if (item.kind === "library") return (await api.libraryOfflineSources(item.path)).length === 0;
    if (item.kind?.startsWith("disk:")) return player.onSameDisk(item.path, item.kind.slice(5));
    return true;
  }

  function preview(node: HTMLImageElement, item: QueueItem) {
    if (kindLabel(item) !== "Video" || typeof IntersectionObserver === "undefined") return;
    const key = JSON.stringify([item.path, item.kind]);
    let visible = false;
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      if (!visible) return;
      pending = pending.then(async () => {
        if (!visible || !(await canPreview(item))) return;
        let url = frames.get(key);
        if (url === undefined) {
          if (!visible) return;
          url = await api.thumbAt(item.path, (item.duration || 10) * 0.1);
          // A drive can change while the thumbnail engine is busy.
          if (!(await canPreview(item))) return;
          frames.set(key, url);
          if (frames.size > 100) frames.delete(frames.keys().next().value!);
        }
        if (visible && url) {
          node.src = url;
          observer.disconnect();
        }
      }).catch(() => undefined);
    });
    observer.observe(node);
    return { destroy() { visible = false; observer.disconnect(); } };
  }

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

  // The sheet owns scrolling. A fixed stride includes the 4px gap and
  // reserves space for a second line of buttons in narrow windows.
  const overscan = 4;
  let listEl = $state<HTMLUListElement | null>(null);
  let sheet: HTMLElement | null = null;
  let actions: HTMLDivElement;
  let stride = $state(54);
  let first = $state(0);
  let page = $state(10);
  let focused = $state<{ uid?: number; index: number; button: number } | null>(null);
  let drag = $state.raw<{ id: number; from: number; y: number; uid?: number; queue: QueueItem[] } | null>(null);
  let destination = $state(-1);
  let edgeFrame = 0;

  const focusIndex = $derived.by(() => {
    if (!focused) return -1;
    const { uid, index } = focused;
    const at = uid === undefined ? -1 : entries.findIndex(entry => entry.uid === uid);
    return at >= 0 ? at : Math.min(index, player.queue.length - 1);
  });

  // Only allocate temporary tokens for rendered rows awaiting store hydration.
  function occurrence(index: number) {
    const item = player.queue[index];
    const entry = entries[index];
    return item && entries.length === player.queue.length && entry?.source === item.path && entry.title === item.name
      ? entry.uid : undefined;
  }
  const pendingKeys = new WeakMap<QueueItem[], Map<number, object>>();
  function rowKey(index: number) {
    const uid = occurrence(index);
    if (uid !== undefined) return uid;
    let keys = pendingKeys.get(player.queue);
    if (!keys) {
      keys = new Map();
      pendingKeys.set(player.queue, keys);
    }
    if (!keys.has(index)) keys.set(index, {});
    return keys.get(index)!;
  }

  const mounted = $derived.by(() => {
    const count = player.queue.length;
    const start = Math.max(0, Math.min(first, count - page) - overscan);
    const end = Math.min(count, first + page + overscan + 1);
    const indices = Array.from({ length: end - start }, (_, i) => start + i);
    // Keep native focus and pointer capture even when their rows leave view.
    for (const i of [focusIndex, drag?.from ?? -1]) {
      if (i >= 0 && i < count && !indices.includes(i)) indices.push(i);
    }
    return indices.sort((a, b) => a - b);
  });

  function measure() {
    if (!sheet || !listEl) return;
    const offset = sheet.getBoundingClientRect().top - listEl.getBoundingClientRect().top;
    first = Math.max(0, Math.floor(offset / stride));
    page = Math.max(1, Math.ceil(sheet.clientHeight / stride));
  }

  function reveal(index: number) {
    if (!sheet || !listEl || index < 0) return;
    const top = listEl.getBoundingClientRect().top - sheet.getBoundingClientRect().top + index * stride;
    const inset = actions.offsetHeight + 8;
    if (top < inset || top + stride > sheet.clientHeight) {
      sheet.scrollTop += top - (inset + sheet.clientHeight - stride) / 2;
    }
    measure();
  }

  // Follow a newly playing occurrence, but don't jump back on reorder
  // or Shuffle when the same video is still playing.
  const playing = $derived(entries[player.queueIndex]?.uid);
  $effect(() => {
    if (playing !== undefined && listEl) {
      void tick().then(() => reveal(player.queueIndex));
    }
  });

  function viewport(node: HTMLUListElement) {
    sheet = node.closest<HTMLElement>(".sheet");
    if (!sheet) return;
    const resize = () => {
      const next = window.matchMedia("(max-width: 520px)").matches ? 88 : 54;
      if (stride !== next && sheet) {
        const anchor = first;
        stride = next;
        void tick().then(() => reveal(anchor));
      }
      measure();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(sheet);
    sheet.addEventListener("scroll", measure);
    resize();
    if (playing === undefined) void tick().then(() => reveal(player.queueIndex));
    return { destroy() {
      observer.disconnect();
      sheet?.removeEventListener("scroll", measure);
      sheet = null;
      if (edgeFrame) cancelAnimationFrame(edgeFrame);
      edgeFrame = 0;
      destination = -1;
      drag = null;
    } };
  }

  function rememberFocus(event: FocusEvent) {
    const row = (event.target as HTMLElement).closest<HTMLElement>("[data-index]");
    if (!row) { focused = null; return; }
    const index = Number(row.dataset.index);
    const button = Array.from(row.querySelectorAll("button")).indexOf(event.target as HTMLButtonElement);
    focused = { uid: occurrence(index), index, button };
  }

  async function focusRow(index: number, button = 0) {
    if (index < 0 || index >= player.queue.length) return;
    reveal(index);
    await tick();
    const row = listEl?.querySelector(`[data-index="${index}"]`);
    const buttons = row?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)");
    if (!buttons?.length) return;
    const preferred = row?.querySelectorAll("button")[button];
    (preferred && !preferred.disabled ? preferred : buttons[button < 0 ? buttons.length - 1 : 0])?.focus();
  }

  $effect(() => {
    const at = focusIndex;
    const old = focused;
    const uid = at >= 0 ? occurrence(at) : undefined;
    if (!old || at < 0) return;
    if (old.index === at && old.uid === uid && document.activeElement !== document.body &&
        !document.activeElement?.matches(":disabled")) return;
    if (document.activeElement === document.body || listEl?.contains(document.activeElement)) {
      untrack(() => void focusRow(at, old.button));
    }
  });

  function onKeydown(event: KeyboardEvent) {
    const target = event.target as HTMLElement;
    const row = target.closest<HTMLElement>("[data-index]");
    const index = row ? Number(row.dataset.index) : Math.max(0, player.queueIndex);
    const direction = event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1 : 0;
    if (event.altKey && direction && row) {
      event.preventDefault();
      player.moveQueueIndex(index, index + direction);
      return;
    }
    if (event.key === "Tab" && row) {
      const buttons = row.querySelectorAll("button:not(:disabled)");
      const next = index + (event.shiftKey ? -1 : 1);
      if (buttons[event.shiftKey ? 0 : buttons.length - 1] === target && next >= 0 && next < player.queue.length) {
        event.preventDefault();
        void focusRow(next, event.shiftKey ? -1 : 0);
      }
      return;
    }
    let next: number;
    if (direction) next = row ? index + direction : index;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = player.queue.length - 1;
    else if (event.key === "PageUp") next = index - page;
    else if (event.key === "PageDown") next = index + page;
    else return;
    event.preventDefault();
    void focusRow(Math.max(0, Math.min(next, player.queue.length - 1)), row ? focused?.button : 0);
  }

  // The captured row stays mounted. Hit test again on every edge-scroll
  // frame, including when the pointer is stationary.
  function startMove(event: PointerEvent, from: number) {
    if (drag || event.button !== 0 || event.pointerType !== "mouse" ||
        (event.target as Element).closest("button")) return;
    event.preventDefault();
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, from, y: event.clientY, uid: occurrence(from), queue: player.queue };
  }

  function trackMove(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.id) return;
    if (edgeFrame) cancelAnimationFrame(edgeFrame);
    const { clientX: x, clientY: y } = event;
    let last = performance.now();
    function hit(now: number) {
      if (!drag) return;
      const bounds = sheet?.getBoundingClientRect();
      const inside = bounds && x >= bounds.left && x <= bounds.right;
      const top = actions.getBoundingClientRect().bottom;
      const point = inside ? Math.max(top + 6, Math.min(y, bounds.bottom - 6)) : y;
      let row = document.elementFromPoint(x, point)?.closest<HTMLElement>("[data-index]");
      // A stationary pointer can land in the 4px gap between two rows.
      if (!row && inside) row = document.elementFromPoint(x, point - 5)?.closest<HTMLElement>("[data-index]");
      destination = row && listEl?.contains(row) && Math.abs(y - drag.y) >= 4
        ? Number(row.dataset.index) : -1;
      if (!inside || !sheet || event.type !== "pointermove" || Math.abs(y - drag.y) < 4) return;
      const edge = point < top + 42 ? -1 : point > bounds.bottom - 42 ? 1 : 0;
      if (!edge) return;
      sheet.scrollTop += edge * Math.max(0, Math.min(40, now - last));
      last = now;
      edgeFrame = requestAnimationFrame(hit);
    }
    hit(last);
  }

  function endMove(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.id) return;
    const { from, uid, queue } = drag;
    if (event.type === "pointerup") trackMove(event);
    if (edgeFrame) cancelAnimationFrame(edgeFrame);
    edgeFrame = 0;
    const to = destination;
    drag = null;
    destination = -1;
    const same = uid === undefined ? queue === player.queue : uid === entries[from]?.uid;
    if (event.type === "pointerup" && same && to >= 0 && from !== to) {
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

  <div class="button-row" bind:this={actions} role="group" aria-label="Queue actions">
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
    {#if player.queueIndex >= 0 && player.queue.length > page}
      <button class="btn small" onclick={() => void focusRow(player.queueIndex)}>Go to current</button>
    {/if}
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
      aria-describedby="queue-hint"
      tabindex="0"
      bind:this={listEl}
      onfocusin={rememberFocus}
      use:viewport
      style:height={`${player.queue.length * stride - 4}px`}
      onkeydown={onKeydown}
    >
      {#each mounted as index (rowKey(index))}
        {@const item = player.queue[index]}
        {@const uid = occurrence(index)}
        {@const current = index === player.queueIndex}
        <li
          data-uid={uid}
          style:top={`${index * stride}px`}
          style:height={`${stride - 4}px`}
          aria-posinset={index + 1}
          aria-setsize={player.queue.length}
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
          {#key JSON.stringify([item.path, item.kind])}
            <span class="preview" aria-hidden="true">
              <img use:preview={item} alt="" draggable="false" onerror={(event) => event.currentTarget.removeAttribute("src")} />
            </span>
          {/key}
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

  <p class="queue-hint" id="queue-hint">Use arrow keys, Page Up, Page Down, Home or End to navigate. Drag an item to reorder, or focus one and press Alt+↑ / Alt+↓. “Next” plays a video right after this one.</p>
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
  .button-row {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--panel);
    box-shadow: 0 -14px 0 0 var(--panel), 0 5px 0 0 var(--panel);
  }
  .queue-list {
    list-style: none;
    margin: 10px 0;
    padding: 0;
    position: relative;
    overflow-anchor: none;
  }
  .queue-item {
    position: absolute;
    inset-inline: 0;
    box-sizing: border-box;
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
  .preview {
    flex: 0 0 64px;
    height: 36px;
    border-radius: 5px;
    overflow: hidden;
    background: var(--line);
    position: relative;
    pointer-events: none;
  }
  .preview::before {
    content: "";
    position: absolute;
    inset: 12px 27px;
    border-left: 10px solid var(--muted);
    border-block: 6px solid transparent;
  }
  .preview img {
    position: relative;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .preview img:not([src]) { opacity: 0; }
  @media (max-width: 520px) {
    .queue-item { flex-wrap: wrap; }
    .queue-controls { flex-basis: 100%; justify-content: flex-end; }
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
