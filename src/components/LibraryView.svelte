<script lang="ts">
  import { onMount, tick } from "svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";
  import { player } from "../lib/player.svelte";
  import { notify, openDialog, closeDialog, openPopover, ui } from "../lib/state.svelte";
  import { folderHolding, folderOf } from "../lib/browse";
  import { api, type LibraryRow } from "../lib/api";
  import { fromKeyboard, openContextMenu } from "../lib/contextMenu.svelte";
  import { libraryMenu } from "../lib/itemMenus";

  // G4.7: the grid of the video library. Title, year and kind on every tile,
  // 60 tiles at a time, a search over the local table, and sorting by title,
  // year or the date a file was added. The whole view works from the keyboard.
  const PAGE = 60;

  let rows = $state<LibraryRow[]>([]);
  let total = $state(0);
  let query = $state("");
  let sort = $state<"title" | "year" | "added">("title");
  let sources = $state<string[]>([]);
  // Tracked folders that cannot be read now. They stay tracked.
  let offline = $state<string[]>([]);
  let busy = $state(false);
  let message = $state("");
  let focusIndex = $state(-1);
  let gridEl = $state<HTMLDivElement | null>(null);
  let posters = $state<Record<number, string>>({});
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  // G4.7: "Fix match" — search by title and year, then pick from the list.
  // Review #14: the editor is bound to the row that opened it. Focusing or
  // sorting the grid behind the editor must never retarget the search or
  // the pick onto another film.
  let fixOpen = $state(false);
  let fixTitle = $state("");
  let fixYear = $state("");
  let fixResults = $state<import("../lib/api").TmdbMatch[]>([]);
  let fixBusy = $state(false);
  let fixNote = $state("");
  let fixTargetId = $state<number | null>(null);
  let fixTargetTitle = $state("");
  let fixTargetKind = $state("");
  let fixSearchToken = 0;

  onMount(() => {
    let mounted = true;
    const loadSources = api.librarySources()
      .then((list) => { sources = list; })
      .catch(() => undefined);
    void Promise.all([refresh(), loadSources]).then(() => {
      if (mounted) void checkSources();
      // Don't claim source stamps for a mount that closed during initialization.
      if (mounted && player.settings.libraryScanOnOpen) void scanOnOpen();
    });
    return () => { mounted = false; };
  });

  // On its own: a share that does not answer must not hold the list back.
  async function checkSources() {
    try {
      offline = sources.length ? await api.libraryOfflineSources() : [];
    } catch {
      offline = [];
    }
  }

  function browseFolder(path: string) {
    ui.folderStart = path;
    openDialog("folders");
  }

  async function scanOnOpen() {
    if (!sources.length) return;
    // The scan records the source stamps only after a complete pass, so finish it even if the view closes now.
    const changed = await api.libraryOpenScanDue().catch(() => false);
    if (!changed) return;
    try {
      const summary = await api.libraryScan();
      message =
        summary.scanned === 0
          ? summary.message
          : `${summary.scanned} files scanned, ${summary.matched} matched` +
            (summary.message ? ` — ${summary.message}` : "");
      await refresh(0);
    } catch (problem) {
      message = String(problem);
    }
  }

  async function refresh(offset = 0) {
    busy = true;
    try {
      const page = await api.libraryList(query, sort, PAGE, offset);
      rows = offset === 0 ? page.rows : [...rows, ...page.rows];
      total = page.total;
      focusIndex = rows.length ? Math.max(0, Math.min(focusIndex, rows.length - 1)) : -1;
      void loadPosters();
    } catch (problem) {
      message = String(problem);
    } finally {
      busy = false;
    }
  }

  async function loadPosters() {
    for (const row of rows) {
      if (!row.poster || posters[row.id]) continue;
      const data = await api.libraryPoster(row.id).catch(() => null);
      if (data) posters = { ...posters, [row.id]: data };
    }
  }

  function onSearch() {
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void refresh(0), 250);
  }

  async function scan() {
    busy = true;
    message = "Scanning…";
    void checkSources();
    try {
      const summary = await api.libraryScan();
      message =
        summary.scanned === 0
          ? summary.message
          : `${summary.scanned} files scanned, ${summary.matched} matched, ${summary.posters} posters` +
            (summary.removed ? `, ${summary.removed} gone` : "") +
            (summary.message ? ` — ${summary.message}` : "");
      await refresh(0);
    } catch (problem) {
      message = String(problem);
    } finally {
      busy = false;
    }
  }

  async function addFolder() {
    try {
      const before = sources.length;
      sources = await api.libraryAddSource();
      // The same list back means the folder dialog was cancelled.
      if (sources.length !== before) await scan();
    } catch (problem) {
      message = String(problem);
    }
  }

  async function removeFolder(path: string) {
    try {
      sources = await api.libraryRemoveSource(path);
      message = `${path} is no longer tracked. Its files are still on disk.`;
      await refresh(0);
    } catch (problem) {
      message = String(problem);
    }
  }

  async function openRow(row: LibraryRow) {
    try {
      // A file on a disconnected folder, or on another disk under the same
      // letter, does not open; the Library stays then and marks it.
      player.libraryOpen = row.path;
      if (await player.openPaths([row.path])) closeDialog();
      else void checkSources();
    } catch (problem) {
      notify(String(problem), { tone: "warn" });
    }
  }

  function openMenu(event: MouseEvent, row: LibraryRow | undefined, anchor?: Element | null) {
    if (!row) return;
    openContextMenu(event, row.title, libraryMenu(row, () => void openRow(row), () => openFix(row), () => void checkSources()), anchor);
  }

  // The arrow keys move a highlight, not the DOM focus: the menu key then
  // reaches the grid itself and means the highlighted tile.
  function gridMenu(event: MouseEvent) {
    if (event.target !== event.currentTarget || !fromKeyboard(event)) return;
    openMenu(event, rows[focusIndex], gridEl?.querySelector(`[data-tile="${focusIndex}"]`));
  }

  function moveFocus(delta: number) {
    if (!rows.length) return;
    focusIndex = Math.min(rows.length - 1, Math.max(0, focusIndex + delta));
    const target = gridEl?.querySelector<HTMLElement>(`[data-tile="${focusIndex}"]`);
    target?.scrollIntoView({ block: "nearest" });
  }

  function onKey(event: KeyboardEvent) {
    if (event.key === "ArrowRight") {
      event.preventDefault();
      moveFocus(1);
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      moveFocus(-1);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      moveFocus(4);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      moveFocus(-4);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const row = rows[focusIndex];
      if (row) void openRow(row);
    }
  }

  function yearOf(row: LibraryRow) {
    return row.year ? String(row.year) : "";
  }

  // G4.7: "Fix match" — a title and a year, a search, then a pick.
  function openFix(row: LibraryRow | undefined = rows[focusIndex]) {
    if (!row) return;
    fixSearchToken += 1;
    fixTargetId = row.id;
    fixTargetTitle = row.title;
    fixTargetKind = row.kind;
    fixOpen = true;
    fixTitle = row.title;
    fixYear = row.year ? String(row.year) : "";
    fixResults = [];
    fixNote = "";
  }

  function closeFix() {
    fixSearchToken += 1;
    fixOpen = false;
    fixTargetId = null;
    fixResults = [];
    fixNote = "";
  }

  async function searchFix() {
    const targetId = fixTargetId;
    if (targetId === null) return;
    const token = ++fixSearchToken;
    fixBusy = true;
    fixNote = "";
    try {
      const year = fixYear.trim() ? Number(fixYear.trim()) : null;
      const found = await api.libraryFindMatch(
        fixTitle.trim() || fixTargetTitle,
        year,
        fixTargetKind,
      );
      // A response from an earlier search, a closed editor or a different
      // target must not land in this editor.
      if (token !== fixSearchToken || fixTargetId !== targetId || !fixOpen) return;
      fixResults = found;
      if (!fixResults.length) fixNote = "Nothing was found on TMDB.";
    } catch (problem) {
      if (token === fixSearchToken && fixTargetId === targetId && fixOpen) {
        fixNote = String(problem);
      }
    } finally {
      if (token === fixSearchToken) fixBusy = false;
    }
  }

  async function pickFix(match: import("../lib/api").TmdbMatch) {
    const targetId = fixTargetId;
    if (targetId === null) return;
    fixBusy = true;
    try {
      await api.librarySetMatch(targetId, match.id, match.posterPath, match.title, match.year);
      closeFix();
      posters = {};
      await refresh(0);
    } catch (problem) {
      // The backend refuses a gone entry; say so here instead of writing
      // the correction onto whatever the grid has focused meanwhile.
      fixNote = String(problem);
    } finally {
      fixBusy = false;
    }
  }

  function kindOf(row: LibraryRow) {
    if (row.kind === "series") return "Series";
    if (row.kind === "film") return "Film";
    return "";
  }
</script>

<Modal title="Library" wide closeOnScrim={false}>
  <div class="library">
    <div class="tools">
      <input
        class="search"
        bind:value={query}
        oninput={onSearch}
        placeholder="Search the library…"
        aria-label="Search the library"
      />
      <select bind:value={sort} onchange={() => void refresh(0)} aria-label="Sort the library">
        <option value="title">By title</option>
        <option value="year">By year</option>
        <option value="added">By date added</option>
      </select>
      <button class="btn small" onclick={() => void scan()} disabled={busy}>Scan now</button>
      <button class="btn small ghost" onclick={() => void addFolder()}>Add a folder…</button>
      <button class="btn small ghost" onclick={() => openFix()} disabled={focusIndex < 0}>Fix match…</button>
      <button class="btn small ghost" onclick={() => openPopover("settings", "online")}>TMDB key…</button>
    </div>

    {#if fixOpen}
      <div class="fix">
        <div class="fix-row">
          <input class="search" bind:value={fixTitle} placeholder="Title" aria-label="Title to look for" />
          <input class="year" bind:value={fixYear} placeholder="Year" aria-label="Year" />
          <button class="btn small" onclick={() => void searchFix()} disabled={fixBusy}>Search</button>
          <button class="btn small ghost" onclick={closeFix}>Cancel</button>
        </div>
        {#if fixNote}<p class="message">{fixNote}</p>{/if}
        {#if fixResults.length}
          <div class="fix-results">
            {#each fixResults as match (match.id)}
              <button class="fix-result" onclick={() => void pickFix(match)} disabled={fixBusy}>
                {match.title}{match.year ? ` (${match.year})` : ""}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    {#if sources.length}
      <ul class="sources" aria-label="Tracked folders">
        {#each sources as source (source)}
          <li class="source">
            <Icon name="folder" size={15} />
            <span class="source-path" title={source}>{source}</span>
            {#if offline.includes(source)}<span class="offline">Not connected</span>{/if}
            <button class="btn small ghost" aria-label={`Browse ${source}`} onclick={() => browseFolder(source)}>Browse</button>
            <button class="btn small ghost" aria-label={`Untrack folder ${source}`} onclick={() => void removeFolder(source)}>Untrack folder</button>
          </li>
        {/each}
      </ul>
      <p class="hint">
        Folders stay here until you untrack them. Untracking never deletes files, and the titles and posters you matched come back if you add the folder again.
        {#if offline.length}A folder that is not connected, or whose drive letter now belongs to another disk, keeps its entries; connect its disk again, then choose Scan now.{/if}
      </p>
    {:else}
      <p class="hint">Add a folder of your own files; GoosePlayer reads it and never writes there.</p>
    {/if}

    {#if message}<p class="message" role="status">{message}</p>{/if}

    <div class="grid" bind:this={gridEl} role="listbox" aria-label="Library" tabindex="0" onkeydown={onKey} oncontextmenu={gridMenu}>
      {#each rows as row, index (row.path)}
        <button
          class="tile"
          class:focused={index === focusIndex}
          role="option"
          aria-selected={index === focusIndex}
          data-tile={index}
          class:away={folderHolding(row.path, offline)}
          title={`${row.title}${row.year ? ` (${row.year})` : ""}\n${row.path}`}
          onclick={() => (focusIndex = index)}
          ondblclick={() => void openRow(row)}
          oncontextmenu={(event) => openMenu(event, row)}
          onfocus={() => (focusIndex = index)}
        >
          {#if posters[row.id]}
            <img class="poster" src={posters[row.id]} alt="" />
          {:else}
            <span class="poster plain"><span>{row.title.slice(0, 1)}</span></span>
          {/if}
          <span class="title">{row.title}</span>
          <span class="where"><bdi>{folderOf(row.path)}</bdi></span>
          <span class="meta">{[yearOf(row), kindOf(row), row.watched ? "Watched" : ""].filter(Boolean).join(" · ")}</span>
          {#if !row.watched && (row.progress ?? 0) > 0}
            <span
              class="watch-progress"
              role="progressbar"
              aria-label={`Progress for ${row.title}`}
              aria-valuemin="0"
              aria-valuemax="100"
              aria-valuenow={Math.round(Math.min(1, Math.max(0, row.progress)) * 100)}
            ><i style={`width:${(Math.min(1, Math.max(0, row.progress)) * 100).toFixed(1)}%`}></i></span>
          {/if}
        </button>
      {/each}
      {#if !rows.length && !busy}
        <p class="empty-notice">{!sources.length ? "The library is empty." : query.trim() ? `Nothing in the library matches “${query.trim()}”.` : "No videos in the library yet. Scan now, or browse a folder to open any file in it."}</p>
      {/if}
    </div>

    <footer class="foot">
      <span>{rows.length} of {total}</span>
      <span class="selected" title={rows[focusIndex]?.path}>{rows[focusIndex]?.path ?? ""}</span>
      {#if rows.length < total}
        <button class="btn small" onclick={() => void refresh(rows.length)} disabled={busy}>More</button>
      {/if}
      <span class="keys">← → ↑ ↓ move · Enter opens</span>
    </footer>
  </div>
</Modal>

<style>
  .library {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: 440px;
  }
  .tools {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .search {
    flex: 1;
    min-width: 180px;
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid var(--line);
    color: var(--text);
    border-radius: 8px;
    padding: 7px 10px;
    font-size: 12.5px;
  }
  select {
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid var(--line);
    color: var(--text);
    border-radius: 8px;
    padding: 6px 8px;
    font-size: 12px;
  }
  .sources {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 132px;
    overflow-y: auto;
  }
  .source {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 6px 4px 10px;
    border-radius: 8px;
    background: rgba(var(--tint), 0.06);
    font-size: 12px;
  }
  .source-path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .source .btn {
    flex: none;
  }
  .offline {
    flex: none;
    font-size: 11px;
    color: var(--danger);
  }
  .fix {
    display: flex;
    flex-direction: column;
    gap: 6px;
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 8px;
  }
  .fix-row {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .fix-row .search {
    flex: 1;
  }
  .fix-row .year {
    width: 70px;
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid var(--line);
    color: var(--text);
    border-radius: 8px;
    padding: 7px 10px;
    font-size: 12.5px;
  }
  .fix-results {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 150px;
    overflow-y: auto;
  }
  .fix-result {
    text-align: left;
    border: 0;
    background: rgba(var(--tint), 0.05);
    color: var(--text);
    border-radius: 6px;
    padding: 5px 8px;
    font-size: 12px;
  }
  .fix-result:hover {
    background: rgba(var(--tint), 0.1);
  }
  .hint,
  .message {
    font-size: 12px;
    opacity: 0.75;
    margin: 0;
  }
  .grid {
    flex: 1;
    overflow-y: auto;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(128px, 1fr));
    gap: 10px;
    align-content: start;
    padding: 4px;
    min-height: 300px;
  }
  .tile {
    display: flex;
    flex-direction: column;
    gap: 4px;
    text-align: left;
    border: 1px solid transparent;
    background: transparent;
    color: var(--text);
    padding: 4px;
    border-radius: 10px;
    min-width: 0;
  }
  .tile.focused,
  .tile:hover {
    border-color: var(--line);
    background: rgba(var(--tint), 0.06);
  }
  .poster {
    width: 100%;
    aspect-ratio: 2 / 3;
    object-fit: cover;
    border-radius: 8px;
    background: rgba(var(--tint), 0.07);
  }
  .poster.plain {
    display: grid;
    place-items: center;
    font-size: 30px;
    opacity: 0.55;
  }
  .title {
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The end of the folder tells two copies apart, so the start is cut. */
  .where {
    font-size: 11px;
    opacity: 0.6;
    direction: rtl;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tile.away {
    opacity: 0.5;
  }
  .selected {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: 11px;
    opacity: 0.6;
  }
  .watch-progress {
    display: block;
    height: 4px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.14);
    overflow: hidden;
  }
  .watch-progress i {
    display: block;
    height: 100%;
    background: var(--accent, #f5b45c);
  }
  .empty-notice {
    grid-column: 1 / -1;
    opacity: 0.6;
    font-size: 12.5px;
  }
  :global([data-theme="light"]) .empty-notice {
    opacity: 0.85;
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 11px;
    opacity: 0.7;
  }
  .foot > :not(.selected) {
    flex: none;
  }
  .keys {
    margin-left: auto;
  }
</style>
