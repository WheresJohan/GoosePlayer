<script lang="ts">
  /**
   * G2 — History panel.
   * Lists recent and in-progress items, searches history, and lets the user
   * clear the whole history or a single entry. Resume is available for each
   * row. Uses existing app.css tokens (btn, input, section, list, muted).
   */
  import { historyApi, type HistoryEntry } from "../lib/history";
  import { askOwner } from "../lib/confirm";
  import { formatTime } from "../lib/format";
  import { player } from "../lib/player.svelte";
  import { openContextMenu } from "../lib/contextMenu.svelte";
  import { recentMenu } from "../lib/itemMenus";

  let { onresume = (source: string, position: number, volume?: string) => undefined, onclose = () => undefined }: {
    onresume?: (source: string, position: number, volume?: string) => void;
    onclose?: () => void;
  } = $props();

  let query = $state("");
  let entries = $state<HistoryEntry[]>([]);
  let mode = $state<"recent" | "progress">("recent");
  let error = $state("");
  let busy = $state(false);

  async function refresh() {
    busy = true;
    error = "";
    try {
      entries = mode === "progress"
        ? await historyApi.inProgress(50)
        : await historyApi.recent(100);
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }

  async function doSearch() {
    if (!query.trim()) {
      await refresh();
      return;
    }
    busy = true;
    error = "";
    try {
      entries = await historyApi.search(query, 100);
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }

  async function clearAll() {
    // The dialog plugin's confirm is async: await it. (Same defect the live
    // review found in the Settings clear; Cancel must not wipe the history.)
    if (!(await askOwner("Clear all play history?"))) return;
    busy = true;
    try {
      await historyApi.clear();
      await refresh();
      await player.refreshHistory().catch(() => undefined);
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }

  async function clearOne(entry: HistoryEntry) {
    try {
      await historyApi.clearOne(entry.source, entry.volume);
      entries = entries.filter((e) => e.id !== entry.id);
      // The shared home list drops the tile immediately, then agrees with storage.
      player.history = player.history.filter((item) => item.source !== entry.source);
      await player.refreshHistory().catch(() => undefined);
    } catch (e) {
      error = String(e);
    }
  }

  function openMenu(event: MouseEvent, entry: HistoryEntry) {
    const row = event.currentTarget as Element;
    openContextMenu(event, entry.title || entry.source, recentMenu(entry, row, () => void resume(entry), () => {
      entries = entries.filter((e) => e.id !== entry.id);
    }));
  }

  async function resume(entry: HistoryEntry) {
    try {
      const position = await historyApi.resume(entry.source, true, entry.volume);
      if (entry.volume === undefined) onresume(entry.source, position ?? entry.position);
      else onresume(entry.source, position ?? entry.position, entry.volume);
    } catch (e) {
      error = String(e);
    }
  }

  function progressPercent(entry: HistoryEntry): number {
    if (entry.duration <= 0) return 0;
    return Math.min(100, Math.max(0, (entry.position / entry.duration) * 100));
  }

  $effect(() => {
    void refresh();
  });
</script>

<section class="history-panel" aria-label="Play history">
  <header class="history-header">
    <h2>History</h2>
    <button class="btn small ghost" onclick={onclose} aria-label="Close history panel">Close</button>
  </header>

  {#if error}
    <p class="history-status error" role="alert">{error}</p>
  {/if}

  <div class="history-toolbar" role="group" aria-label="History filters">
    <div class="segmented" role="group" aria-label="History view">
      <button class:active={mode === "recent"} onclick={() => { mode = "recent"; void refresh(); }} aria-pressed={mode === "recent"}>Recent</button>
      <button class:active={mode === "progress"} onclick={() => { mode = "progress"; void refresh(); }} aria-pressed={mode === "progress"}>In progress</button>
    </div>
    <form onsubmit={(event) => { event.preventDefault(); void doSearch(); }} role="search">
      <label class="sr-only" for="history-search">Search history</label>
      <input
        id="history-search"
        class="input"
        type="search"
        placeholder="Search title or source…"
        bind:value={query}
        aria-label="Search history"
      />
      <button class="btn small" type="submit" disabled={busy}>Search</button>
    </form>
    <button class="btn small danger" onclick={() => void clearAll()} disabled={busy || entries.length === 0}>Clear all</button>
  </div>

  {#if entries.length === 0}
    <p class="history-empty">Nothing here yet. Play a file, link or station to see it in history.</p>
  {:else}
    <ul class="history-list" aria-label="History entries">
      {#each entries as entry (entry.id)}
        <li class="history-item" oncontextmenu={(event) => openMenu(event, entry)}>
          <button
            class="history-main"
            aria-label={`Play ${entry.title || entry.source} from ${formatTime(entry.position)}`}
            onclick={() => void resume(entry)}
          >
            <span class="history-title" title={entry.source}>{entry.title || entry.source}</span>
            <span class="history-kind muted">{entry.kind === "url" ? "Link" : entry.kind}</span>
            {#if entry.duration > 0}
              <span class="history-progress" aria-hidden="true">
                <span class="history-progress-fill" style={`width:${progressPercent(entry)}%`}></span>
              </span>
              <span class="muted history-time">{formatTime(entry.position)} of {formatTime(entry.duration)}</span>
            {/if}
          </button>
          <button
            class="btn small ghost danger"
            aria-label={`Remove ${entry.title || entry.source} from history`}
            title="Remove from history and forget the resume point"
            onclick={() => void clearOne(entry)}
          >Remove</button>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .history-panel {
    padding: 14px;
    color: var(--text);
  }
  .history-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 10px;
  }
  .history-header h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 650;
  }
  .history-toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    margin-bottom: 10px;
  }
  .history-toolbar form {
    display: flex;
    gap: 6px;
    flex: 1;
    min-width: 180px;
  }
  .segmented {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 9px;
    overflow: hidden;
  }
  .segmented button {
    border: 0;
    background: transparent;
    color: var(--muted);
    padding: 5px 9px;
    font-size: 12px;
  }
  .segmented button.active {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .history-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 360px;
    overflow-y: auto;
  }
  .history-item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid var(--line);
    border-radius: 9px;
    background: var(--panel-2);
  }
  .history-main {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 4px;
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
    padding: 2px 0;
  }
  .history-main:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .history-title {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .muted {
    color: var(--muted);
  }
  .history-kind {
    font-size: 11px;
    text-transform: capitalize;
  }
  .history-progress {
    display: block;
    height: 3px;
    border-radius: 99px;
    background: var(--line);
    overflow: hidden;
  }
  .history-progress-fill {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .history-time {
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .history-status {
    margin: 6px 0;
    font-size: 12px;
  }
  .history-status.error {
    color: var(--danger);
  }
  .history-empty {
    color: var(--muted);
    font-size: 12px;
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }
</style>
