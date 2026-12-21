<script lang="ts">
  import { onMount, tick } from "svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";
  import { player } from "../lib/player.svelte";
  import { closeDialog, notify, openDialog, ui } from "../lib/state.svelte";
  import { api, type BrowseEntry, type BrowseListing, type Place } from "../lib/api";
  import { crumbs, formatSize, formatWhen, rowLabel } from "../lib/browse";

  // G3: the folder browser. The side list holds the drives, the owner's
  // shares, the media servers and the library; the right side holds one
  // folder's folders, media files and playlists.
  let listing = $state<BrowseListing | null>(null);
  let places = $state<Place[]>([]);
  let recent = $state<string[]>([]);
  let error = $state("");
  let busy = $state(false);
  let focusIndex = $state(-1);
  let back = $state<string[]>([]);
  let forward = $state<string[]>([]);
  let listEl = $state<HTMLDivElement | null>(null);
  let jump = $state("");
  let addOpen = $state(false);
  let addName = $state("");
  let addPath = $state("");
  let addError = $state("");
  let serverOpen = $state(false);
  let serverName = $state("");
  let serverAddress = $state("");
  let serverError = $state("");
  let serverBusy = $state(false);
  let found = $state<{ name: string; description: string }[]>([]);
  // J2.5: a saved media server browses through its own ContentDirectory.
  let serverMode = $state<{ description: string; name: string } | null>(null);
  let serverRows = $state<import("../lib/api").DlnaRow[]>([]);
  let serverStack = $state<{ id: string; title: string }[]>([]);
  let serverTotal = $state(0);

  const rows = $derived(listing?.entries ?? []);
  const parts = $derived(listing?.drives ? [] : crumbs(listing?.path ?? ""));

  let pathEl = $state<HTMLDivElement | null>(null);
  // The open folder is the last part of a long path, so keep the end in view.
  $effect(() => {
    void [parts, serverStack];
    if (pathEl) pathEl.scrollLeft = pathEl.scrollWidth;
  });

  onMount(() => {
    void open(null, false, true);
    void api.browseRecent().then((list) => (recent = list)).catch(() => undefined);
  });

  async function open(path: string | null, keepFocus = false, first = false) {
    if (busy) return;
    busy = true;
    error = "";
    try {
      const answer = await api.browseList(path);
      listing = answer;
      places = answer.places;
      focusIndex = answer.entries.length ? 0 : -1;
      if (!keepFocus) {
        // Focus the list, not the button that opened it.
        void tick().then(() => listEl?.focus());
      } else if (first) {
        focusIndex = -1;
      }
    } catch (problem) {
      error = String(problem);
    } finally {
      busy = false;
    }
  }

  function go(path: string | null) {
    if (listing && !listing.drives && listing.path) {
      back = [...back, listing.path];
    }
    forward = [];
    void open(path);
  }

  function goUp() {
    if (!listing) return;
    if (listing.drives) return;
    if (!listing.path) return;
    if (!listing.parent) {
      // A drive root's parent is the drive list.
      go(null);
      return;
    }
    go(listing.parent);
  }

  function goBack() {
    const last = back[back.length - 1];
    if (!last) return;
    back = back.slice(0, -1);
    if (listing && !listing.drives) forward = [listing.path, ...forward];
    void open(last);
  }

  function goForward() {
    const next = forward[0];
    if (!next) return;
    forward = forward.slice(1);
    if (listing && !listing.drives) back = [...back, listing.path];
    void open(next);
  }

  function placeClick(place: Place) {
    if (place.kind === "library") {
      openDialog("library");
      return;
    }
    if (place.kind === "server") {
      // J2.5: a saved server's folders come from its own browse call.
      void openServer(place);
      return;
    }
    serverMode = null;
    void open(place.path);
  }

  async function openServer(place: Place, objectId = "0", stack: { id: string; title: string }[] = []) {
    busy = true;
    serverError = "";
    try {
      const answer = await api.dlnaBrowse(place.path, objectId, 0);
      serverMode = { description: place.path, name: place.label };
      serverRows = answer.rows;
      serverTotal = answer.total;
      serverStack = stack;
      focusIndex = answer.rows.length ? 0 : -1;
      error = "";
    } catch (problem) {
      serverError = String(problem);
    } finally {
      busy = false;
    }
  }

  async function serverUp() {
    if (!serverMode) return;
    const stack = serverStack.slice(0, -1);
    const parent = stack.length ? stack[stack.length - 1].id : "0";
    const place: Place = { kind: "server", label: serverMode.name, path: serverMode.description };
    await openServer(place, parent, stack);
  }

  /// The server's own root, from a button or a key.
  function serverRoot() {
    const mode = serverMode;
    if (!mode) return;
    void openServer({ kind: "server", label: mode.name, path: mode.description }, "0", []);
  }

  /// Enter on a folder row inside a server.
  function enterServerRow(row: import("../lib/api").DlnaRow) {
    const mode = serverMode;
    if (!mode || !row.container) return;
    void openServer(
      { kind: "server", label: mode.name, path: mode.description },
      row.id,
      [...serverStack, { id: row.id, title: row.title }],
    );
  }

  async function playServerRow(row: import("../lib/api").DlnaRow) {
    if (!row.url) {
      // J2.6: the row says why there is no playable address (another
      // computer, a scheme that is not http or https, or no address at all).
      notify(row.reason || "That file is not on the media server anymore.", { tone: "warn", ms: 7000 });
      return;
    }
    try {
      // J2.5: a media server's file opens as a link, through the link path.
      const opened = await player.openLink(row.url);
      closeAfterOpen(opened);
    } catch (problem) {
      notify(String(problem), { tone: "warn" });
    }
  }

  // Opening a file leaves the folders behind: the window closes only when
  // this row's open actually succeeded. The outcome comes from the open
  // itself, not from `player.hasFile`: a file loaded earlier leaves that
  // true even when this open fails. A playlist picker that replaced this
  // dialog keeps its place either way.
  function closeAfterOpen(opened: boolean) {
    if (opened && ui.dialog === "folders") closeDialog();
  }

  async function openRow(row: BrowseEntry) {
    if (row.kind === "folder") {
      go(row.path);
      return;
    }
    try {
      const opened =
        row.kind === "playlist"
          ? // A playlist keeps its own flow: it becomes a queue.
            await player.openPath(row.path)
          : // G3.3: the same plan a dropped file gets.
            await player.openPaths([row.path]);
      closeAfterOpen(opened);
    } catch (problem) {
      notify(String(problem), { tone: "warn" });
    }
  }

  function clickRow(index: number) {
    focusIndex = index;
  }

  function dblClickRow(index: number) {
    const row = rows[index];
    if (row) void openRow(row);
  }

  function moveFocus(delta: number) {
    if (!rows.length) return;
    const next = Math.min(rows.length - 1, Math.max(0, focusIndex + delta));
    focusIndex = next;
    const target = listEl?.querySelector<HTMLElement>(`[data-row="${next}"]`);
    target?.scrollIntoView({ block: "nearest" });
  }

  function onListKey(event: KeyboardEvent) {
    // The modified keys come first: Alt+ArrowUp is "up", not "move the focus".
    if (event.altKey && event.key === "ArrowUp") {
      event.preventDefault();
      if (serverMode) void serverUp();
      else goUp();
      return;
    }
    if (event.altKey && event.key === "ArrowLeft") {
      event.preventDefault();
      if (!serverMode) goBack();
      return;
    }
    if (event.altKey && event.key === "ArrowRight") {
      event.preventDefault();
      if (!serverMode) goForward();
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      moveFocus(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      moveFocus(-1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (serverMode) {
        const row = serverRows[focusIndex];
        if (!row) return;
        if (row.container) {
          enterServerRow(row);
        } else {
          void playServerRow(row);
        }
        return;
      }
      const row = rows[focusIndex];
      if (row) void openRow(row);
    } else if (event.key === "Alt+ArrowUp" || (event.altKey && event.key === "ArrowUp")) {
      event.preventDefault();
    } else if (event.key === "Backspace" && (serverMode ? !serverRows.length : !rows.length)) {
      // G3.4: Backspace leaves an empty list only.
      event.preventDefault();
      if (serverMode) void serverUp();
      else goUp();
    } else if (event.key === "Home") {
      event.preventDefault();
      focusIndex = (serverMode ? serverRows.length : rows.length) ? 0 : -1;
    } else if (event.key === "End") {
      event.preventDefault();
      const total = serverMode ? serverRows.length : rows.length;
      focusIndex = total ? total - 1 : -1;
    }
  }

  async function addShare() {
    addError = "";
    try {
      places = await api.addShare(addName, addPath);
      addOpen = false;
      addName = "";
      addPath = "";
      notify("Share added", { tone: "ok", ms: 2000 });
    } catch (problem) {
      addError = String(problem);
    }
  }

  async function removePlace(place: Place) {
    try {
      places =
        place.kind === "share"
          ? await api.removeShare(place.path)
          : await api.removeServer(place.path);
      if (listing) listing = { ...listing, places };
    } catch (problem) {
      notify(String(problem), { tone: "warn" });
    }
  }

  async function findServers() {
    serverError = "";
    serverBusy = true;
    found = [];
    try {
      found = await api.dlnaDiscover();
      if (!found.length) serverError = "No media servers answered. Check that one is on.";
    } catch (problem) {
      serverError = String(problem);
    } finally {
      serverBusy = false;
    }
  }

  async function saveServer(address: string, name: string) {
    try {
      places = await api.addServer(name, address);
      serverOpen = false;
      found = [];
      serverName = "";
      serverAddress = "";
      notify("Media server added", { tone: "ok", ms: 2000 });
    } catch (problem) {
      serverError = String(problem);
    }
  }

  function sizeOf(row: BrowseEntry) {
    return row.kind === "folder" ? "" : formatSize(row.size);
  }
</script>

<Modal title="Folders" wide closeOnScrim={false}>
  <div class="browse">
    <aside class="places" aria-label="Places">
      {#each places as place (place.kind + place.path)}
        <div class="place-row">
          <button
            class="place"
            class:active={listing && !listing.drives && listing.path === place.path}
            onclick={() => placeClick(place)}
            title={place.path || place.label}
          >
            <span class="place-kind">{place.kind === "drive" ? "▣" : place.kind === "library" ? "▤" : "▥"}</span>
            <span class="place-label">{place.label}</span>
          </button>
          {#if place.kind === "share" || place.kind === "server"}
            <button
              class="place-remove"
              aria-label={`Remove ${place.label}`}
              title="Remove"
              onclick={() => void removePlace(place)}
            >✕</button>
          {/if}
        </div>
      {/each}
      <div class="place-actions">
        <button class="btn small ghost" onclick={() => (addOpen = !addOpen)}>Add a share…</button>
        <button class="btn small ghost" onclick={() => (serverOpen = !serverOpen)}>Add a media server</button>
      </div>
      {#if addOpen}
        <div class="place-form">
          <input bind:value={addPath} placeholder="\\server\share" aria-label="Share path" />
          <input bind:value={addName} placeholder="Name (optional)" aria-label="Share name" />
          <button class="btn small" onclick={() => void addShare()}>Add</button>
          {#if addError}<p class="form-error">{addError}</p>{/if}
          <p class="hint">GoosePlayer keeps the path only. Windows keeps the sign-in; open the share once in File Explorer if it asks.</p>
        </div>
      {/if}
      {#if serverOpen}
        <div class="place-form">
          <button class="btn small" onclick={() => void findServers()} disabled={serverBusy}>
            {serverBusy ? "Searching…" : "Search my network"}
          </button>
          {#if serverError}<p class="form-error">{serverError}</p>{/if}
          {#each found as server (server.description)}
            <button class="found" onclick={() => void saveServer(server.description, server.name)}>
              {server.name}
            </button>
          {/each}
          <input bind:value={serverAddress} placeholder="Or a description address (http…)" aria-label="Server description address" />
          <input bind:value={serverName} placeholder="Name (optional)" aria-label="Server name" />
          <button class="btn small" onclick={() => void saveServer(serverAddress, serverName)} disabled={!serverAddress}>
            Add
          </button>
        </div>
      {/if}
      {#if recent.length}
        <h4 class="recent-title">Recent folders</h4>
        {#each recent as folder (folder)}
          <button class="recent" title={folder} onclick={() => void open(folder)}>{folder}</button>
        {/each}
      {/if}
    </aside>

    <section class="browser">
      <div class="tools">
        <button
          class="tool"
          onclick={() => (serverMode ? void serverUp() : goUp())}
          disabled={serverMode ? !serverStack.length : !listing || listing.drives}
          title="Up (Alt+Up)"
          aria-label="Up"
        >
          ↑
        </button>
        <button class="tool" onclick={goBack} disabled={!back.length || !!serverMode} title="Back (Alt+Left)" aria-label="Back">
          ←
        </button>
        <button class="tool" onclick={goForward} disabled={!forward.length || !!serverMode} title="Forward" aria-label="Forward">
          →
        </button>
        <div class="path" bind:this={pathEl} title={serverMode ? serverMode.description : listing?.path ?? ""}>
          {#if serverMode}
            <button class="crumb" onclick={serverRoot}>{serverMode.name}</button>
            {#each serverStack as part (part.id)}
              <span class="crumb current">{part.title}</span>
            {/each}
          {:else if listing?.drives}
            <span class="crumb current">This PC</span>
          {:else}
            <button class="crumb" onclick={() => go(null)}>This PC</button>
            {#each parts as part (part.path)}
              <button class="crumb" onclick={() => void open(part.path)}>{part.label}</button>
            {/each}
          {/if}
        </div>
        <span class="working" class:on={busy}>Working…</span>
        <input
          class="jump"
          bind:value={jump}
          placeholder="Go to a folder…"
          aria-label="Go to a folder"
          onkeydown={(event) => {
            if (event.key === "Enter" && jump.trim()) {
              event.preventDefault();
              serverMode = null;
              void open(jump.trim());
            }
          }}
        />
      </div>

      {#if error}
        <div class="browse-error" role="alert">{error}</div>
      {/if}
      {#if serverError}
        <div class="browse-error" role="alert">{serverError}</div>
      {/if}

      <div
        class="rows"
        role="listbox"
        aria-label={serverMode ? `Files on ${serverMode.name}` : listing?.drives ? "Drives" : `Files in ${listing?.path ?? ""}`}
        tabindex="0"
        bind:this={listEl}
        onkeydown={onListKey}
      >
        {#if serverMode}
          {#each serverRows as row, index (row.id)}
            <button
              class="row"
              class:focused={index === focusIndex}
              role="option"
              aria-selected={index === focusIndex}
              data-row={index}
              title={row.title}
              onclick={() => (focusIndex = index)}
              ondblclick={() => {
                if (row.container) enterServerRow(row);
                else void playServerRow(row);
              }}
              onfocus={() => (focusIndex = index)}
            >
              <span class="glyph" aria-hidden="true">{row.container ? "▸" : "▶"}</span>
              <span class="name">{row.title}</span>
              <span class="kind">{row.container ? "" : "Media"}</span>
              <span class="size">{row.container ? "" : formatSize(row.size)}</span>
              <span class="when"></span>
            </button>
          {/each}
          {#if !serverRows.length && !busy}
            <p class="empty-notice">This server has no folders or files here.</p>
          {/if}
          {#if serverTotal > serverRows.length}
            <p class="more">and {serverTotal - serverRows.length} more; open a folder or ask again</p>
          {/if}
        {:else if listing?.drives}
          {#each places.filter((place) => place.kind === "drive") as drive (drive.path)}
            <button class="row" role="option" aria-selected="false" onclick={() => void open(drive.path)}>
              <span class="glyph" aria-hidden="true">▣</span>
              <span class="name">{drive.label}</span>
            </button>
          {/each}
        {:else}
          {#each rows as row, index (row.path)}
            <button
              class="row"
              class:focused={index === focusIndex}
              role="option"
              aria-selected={index === focusIndex}
              data-row={index}
              title={rowLabel(row)}
              onclick={() => clickRow(index)}
              ondblclick={() => dblClickRow(index)}
              onfocus={() => (focusIndex = index)}
            >
              <span class="glyph" aria-hidden="true">{row.kind === "folder" ? "▸" : row.kind === "playlist" ? "☰" : "▶"}</span>
              <span class="name">{row.name}</span>
              <span class="kind">{row.kind === "folder" ? "Folder" : row.kind === "playlist" ? "Playlist" : "Media"}</span>
              <span class="size">{sizeOf(row)}</span>
              <span class="when">{formatWhen(row.modified)}</span>
            </button>
          {/each}
          {#if !rows.length && !busy}
            <p class="empty-notice">This folder has no folders or media files.</p>
          {/if}
          {#if listing && listing.more > 0}
            <p class="more">and {listing.more} more</p>
          {/if}
        {/if}
      </div>
      <footer class="foot">
        <span>
          {#if serverMode}
            {serverRows.length} of {serverTotal} from {serverMode.name}
          {:else if listing?.drives}
            Pick a drive, or a place on the left.
          {:else}
            {rows.length}{listing && listing.more ? ` of ${rows.length + listing.more}` : ""} shown
          {/if}
        </span>
        <span class="keys">↑ ↓ move · Enter open · Alt+↑ up · Alt+← back · Backspace leaves an empty list</span>
      </footer>
    </section>
  </div>
</Modal>

<style>
  .browse {
    display: grid;
    grid-template-columns: 220px 1fr;
    gap: 14px;
    min-height: 420px;
  }
  .places {
    display: flex;
    flex-direction: column;
    gap: 2px;
    border-right: 1px solid var(--line);
    padding-right: 10px;
    max-height: 62vh;
    overflow-y: auto;
  }
  .place-row {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .place {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    text-align: left;
    border: 0;
    background: transparent;
    color: var(--text);
    padding: 6px 8px;
    border-radius: 8px;
    font-size: 13px;
    overflow: hidden;
  }
  .place.active,
  .place:hover {
    background: rgba(var(--tint), 0.08);
  }
  .place-kind {
    opacity: 0.6;
  }
  .place-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .place-remove {
    border: 0;
    background: transparent;
    color: rgba(var(--tint), 0.45);
    font-size: 11px;
    padding: 2px;
  }
  .place-actions {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 8px;
  }
  .place-form {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 6px;
  }
  .place-form input {
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid var(--line);
    color: var(--text);
    border-radius: 8px;
    padding: 6px 8px;
    font-size: 12px;
  }
  .form-error {
    color: #ff9a9a;
    font-size: 11.5px;
    margin: 0;
  }
  .hint {
    font-size: 11px;
    opacity: 0.6;
    margin: 0;
    line-height: 1.35;
  }
  .found {
    text-align: left;
    border: 1px solid var(--line);
    background: rgba(255, 255, 255, 0.05);
    color: var(--text);
    border-radius: 8px;
    padding: 6px 8px;
    font-size: 12px;
  }
  .recent-title {
    margin: 10px 0 2px;
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    opacity: 0.55;
  }
  .recent {
    flex: none;
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
    font-size: 11.5px;
    opacity: 0.75;
    padding: 3px 8px;
    border-radius: 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .recent:hover {
    background: rgba(var(--tint), 0.06);
  }
  .browser {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 8px;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .tool {
    border: 1px solid var(--line);
    background: rgba(255, 255, 255, 0.05);
    color: var(--text);
    border-radius: 8px;
    width: 30px;
    height: 28px;
    font-size: 14px;
    flex: none;
  }
  .tool:disabled {
    opacity: 0.35;
  }
  .path {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    overflow-x: auto;
    white-space: nowrap;
    flex: 1;
  }
  .crumb {
    border: 0;
    background: transparent;
    color: var(--accent);
    font-size: 12.5px;
    padding: 2px 4px;
    border-radius: 6px;
  }
  .crumb:hover {
    background: rgba(var(--tint), 0.07);
  }
  .crumb + .crumb::before {
    content: "›";
    margin-right: 4px;
    opacity: 0.4;
    color: var(--text);
  }
  .crumb.current {
    color: var(--text);
    opacity: 0.7;
  }
  .working {
    font-size: 11.5px;
    opacity: 0;
    transition: opacity 0.15s ease;
    flex: none;
  }
  .working.on {
    opacity: 0.7;
  }
  .jump {
    flex: none;
    width: 170px;
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid var(--line);
    color: var(--text);
    border-radius: 8px;
    padding: 5px 8px;
    font-size: 11.5px;
  }
  .browse-error {
    border: 1px solid rgba(255, 138, 138, 0.6);
    background: rgba(80, 20, 20, 0.35);
    border-radius: 10px;
    padding: 8px 10px;
    font-size: 12.5px;
  }
  .rows {
    flex: 1;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: 10px;
    min-height: 260px;
    padding: 4px;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .rows:focus-visible {
    outline: 1px solid var(--accent);
  }
  .row {
    display: grid;
    grid-template-columns: 18px 1fr 64px 80px 118px;
    gap: 8px;
    align-items: center;
    text-align: left;
    border: 0;
    background: transparent;
    color: var(--text);
    padding: 5px 8px;
    border-radius: 6px;
    font-size: 12.5px;
  }
  .row.focused,
  .row:hover {
    background: rgba(var(--tint), 0.08);
  }
  .row .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .glyph {
    opacity: 0.55;
    font-size: 10px;
  }
  .kind,
  .size,
  .when {
    opacity: 0.6;
    font-size: 11.5px;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty-notice,
  .more {
    opacity: 0.6;
    font-size: 12px;
    padding: 8px;
  }
  :global([data-theme="light"]) :is(.hint, .empty-notice, .more) {
    opacity: 0.85;
  }
  .foot {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    font-size: 11px;
    opacity: 0.55;
  }
  .keys {
    text-align: right;
  }
  /* Small window: the name needs the room. */
  @media (max-width: 760px) {
    .browse {
      grid-template-columns: 170px 1fr;
    }
    .row {
      grid-template-columns: 18px 1fr 64px;
    }
    .kind,
    .when {
      display: none;
    }
  }
</style>
