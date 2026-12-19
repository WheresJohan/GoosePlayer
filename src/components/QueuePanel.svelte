<script lang="ts">
  /**
   * G1 — Play queue panel.
   * Shows the SQLite-backed queue, supports drag-and-drop and keyboard
   * reordering (Alt+ArrowUp / Alt+ArrowDown), and saves/loads m3u playlists.
   *
   * Styling uses only existing tokens from app.css (btn, input, list, section).
   */
  import { onMount } from "svelte";
  import { queueStore } from "../lib/queueStore";
  import type { QueueStoreEntry } from "../lib/queueStore";

  let { onplay = (index: number) => undefined, onclose = () => undefined }: {
    onplay?: (index: number) => void;
    onclose?: () => void;
  } = $props();

  let busy = $state(false);
  let status = $state("");

  // The store is a plain TS object (also used in unit tests), so the panel
  // subscribes to it instead of relying on rune reactivity.
  let entries = $state<QueueStoreEntry[]>([]);
  let currentIndex = $state(-1);
  let error = $state("");

  onMount(() => {
    const stop = queueStore.subscribe((state) => {
      entries = state.entries;
      busy = state.loading;
      currentIndex = state.currentIndex;
      error = state.error ?? "";
    });
    void refresh();
    return stop;
  });

  async function refresh() {
    busy = true;
    await queueStore.load();
    busy = false;
    status = "";
  }

  function onKeydown(event: KeyboardEvent, index: number) {
    if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      void queueStore.reorder(index, event.key === "ArrowUp" ? index - 1 : index + 1);
    }
  }

  function onDragStart(event: DragEvent, index: number) {
    event.dataTransfer?.setData("text/plain", String(index));
    if (event.dataTransfer) event.dataTransfer.effectAllowed = "move";
  }

  function onDrop(event: DragEvent, index: number) {
    event.preventDefault();
    const raw = event.dataTransfer?.getData("text/plain");
    if (raw === undefined || raw === "") return;
    const from = Number(raw);
    if (Number.isFinite(from)) void queueStore.reorder(from, index);
  }

  async function pickSave() {
    // The dialog plugin is used elsewhere in the app; this panel reports the
    // chosen path to the host which can wrap it with plugin-dialog.
    const path = window.prompt("Save queue as .m3u8 file (full path):", "queue.m3u8");
    if (!path) return;
    busy = true;
    try {
      const count = await queueStore.save(path);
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
      status = `Loaded ${count} entries`;
    } catch {
      status = queueStore.state.error ?? "Could not load the playlist.";
    }
    busy = false;
  }
</script>

<section class="queue-panel" aria-label="Play queue">
  <header class="queue-header">
    <h2>Play queue</h2>
    <button class="btn small ghost" onclick={onclose} aria-label="Close queue panel">Close</button>
  </header>

  {#if status}
    <p class="queue-status" role="status">{status}</p>
  {/if}
  {#if error}
    <p class="queue-status error" role="alert">{error}</p>
  {/if}

  <div class="button-row" role="group" aria-label="Queue actions">
    <button class="btn small" onclick={() => void refresh()} disabled={busy}>Refresh</button>
    <button class="btn small" onclick={() => void queueStore.sortNaturally()} disabled={busy || entries.length < 2}>Natural sort</button>
    <button class="btn small" onclick={() => void pickSave()} disabled={busy || entries.length === 0}>Save…</button>
    <button class="btn small" onclick={() => void pickLoad()} disabled={busy}>Load…</button>
  </div>

  {#if entries.length === 0}
    <p class="queue-empty">The queue is empty. Open a file or folder to fill it.</p>
  {:else}
    <ul
      class="queue-list"
      role="listbox"
      aria-label="Queue entries"
      tabindex="0"
      onkeydown={(event) => {
        const target = event.target as HTMLElement;
        const li = target.closest<HTMLElement>("[data-index]");
        if (li) onKeydown(event, Number(li.dataset.index));
      }}
    >
      {#each entries as entry, index (entry.uid ?? entry.id)}
        <li
          id={`queue-item-${entry.uid ?? entry.id}`}
          class="queue-item"
          class:playing={index === currentIndex}
          draggable="true"
          role="option"
          aria-selected={index === currentIndex}
          data-index={index}
          aria-label={`Queue item ${index + 1}: ${entry.title || entry.source}. Use Alt plus Up or Down to reorder.`}
          ondragstart={(event) => onDragStart(event, index)}
          ondragover={(event) => event.preventDefault()}
          ondrop={(event) => onDrop(event, index)}
          ondblclick={() => onplay(index)}
        >
          <span class="queue-index" aria-hidden="true">{index + 1}</span>
          <span class="queue-title" title={entry.source}>{entry.title || entry.source}</span>
          <span class="queue-controls" role="group" aria-label={`Move ${entry.title || entry.source}`}>
            <button
              class="btn small ghost"
              aria-label={`Move ${entry.title || entry.source} up`}
              onclick={() => void queueStore.moveUp(index)}
              disabled={index === 0}
            >↑</button>
            <button
              class="btn small ghost"
              aria-label={`Move ${entry.title || entry.source} down`}
              onclick={() => void queueStore.moveDown(index)}
              disabled={index === entries.length - 1}
            >↓</button>
          </span>
        </li>
      {/each}
    </ul>
  {/if}

  <p class="queue-hint">Drag an item to reorder, or focus one and press Alt+↑ / Alt+↓.</p>
</section>

<style>
  .queue-panel {
    padding: 14px;
    color: var(--text);
  }
  .queue-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 10px;
  }
  .queue-header h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 650;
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
  .queue-item:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .queue-item.playing {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .queue-index {
    color: var(--muted);
    font-size: 12px;
    min-width: 22px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .queue-title {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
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
