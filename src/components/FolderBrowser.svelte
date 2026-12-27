<script lang="ts">
  import { onMount, tick } from "svelte";
  import Modal from "./Modal.svelte";
  import Icon from "./Icon.svelte";
  import { player } from "../lib/player.svelte";
  import { closeDialog, notify, openDialog, ui } from "../lib/state.svelte";
  import { api, type BrowseEntry, type BrowseListing, type Place } from "../lib/api";
  import { fromKeyboard, openContextMenu } from "../lib/contextMenu.svelte";
  import { browseMenu } from "../lib/itemMenus";
  import { crumbs, folderHolding, formatSize, formatWhen, kindLabel, rowLabel, samePath } from "../lib/browse";

  // G3: the folder browser. The side list holds the drives, the owner's
  // shares, the media servers and the library; the right side holds one
  // folder's folders, media files and playlists.
  type Step = "go" | "back" | "forward";
  let listing = $state<BrowseListing | null>(null);
  let places = $state<Place[]>([]);
  let recent = $state<string[]>([]);
  // A folder that would not open. The list stays where it was, so the way out
  // is still there; "Try again" repeats the same step.
  let failed = $state<{ path: string | null; step: Step; message: string } | null>(null);
  let busy = $state(false);
  let focusIndex = $state(-1);
  // `null` is "This PC", the drive list.
  let back = $state<(string | null)[]>([]);
  let forward = $state<(string | null)[]>([]);
  // The folders the library tracks.
  let sources = $state<string[]>([]);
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

  const here = $derived(listing && !listing.drives ? listing.path : null);
  const rows = $derived<BrowseEntry[]>(
    listing?.drives
      ? places
          .filter((place) => place.kind === "drive")
          .map((place) => ({ name: place.label, path: place.path, kind: "drive", size: 0, modified: 0 }))
      : (listing?.entries ?? []),
  );
  const rowCount = $derived(serverMode ? serverRows.length : rows.length);
  // The tracked folder that already covers the open one, if any.
  const trackedBy = $derived(here === null ? undefined : folderHolding(here, sources));
  const parts = $derived(listing?.drives ? [] : crumbs(listing?.path ?? ""));

  let pathEl = $state<HTMLDivElement | null>(null);
  // The open folder is the last part of a long path, so keep the end in view.
  $effect(() => {
    void [parts, serverStack];
    if (pathEl) pathEl.scrollLeft = pathEl.scrollWidth;
  });

  onMount(() => {
    const start = ui.folderStart;
    ui.folderStart = null;
    void open(start);
    void api.browseRecent().then((list) => (recent = list)).catch(() => undefined);
    void api.librarySources().then((list) => (sources = list ?? [])).catch(() => undefined);
  });

  // The newest request wins: a share that takes long to answer must not lock
  // the browser, or replace the folder the owner went to meanwhile.
  let request = 0;

  async function open(path: string | null, step: Step = "go") {
    const mine = ++request;
    busy = true;
    failed = null;
    try {
      const answer = await api.browseList(path);
      if (mine !== request) return;
      const first = !listing;
      const left = here;
      const now = answer.drives ? null : answer.path;
      if (step === "back") {
        back = back.slice(0, -1);
        forward = [left, ...forward];
      } else if (step === "forward") {
        forward = forward.slice(1);
        back = [...back, left];
      } else if (!first && left !== now) {
        back = [...back, left];
        forward = [];
      }
      listing = answer;
      places = answer.places;
      serverMode = null;
      serverError = "";
      // Going up lands on the folder just left.
      const from = left === null ? -1 : rows.findIndex((row) => samePath(row.path, left));
      focusIndex = rows.length ? Math.max(0, from) : -1;
      // Focus the list, not the button that opened it.
      await tick();
      listEl?.focus({ preventScroll: true });
      showFocused();
    } catch (problem) {
      if (mine !== request) return;
      failed = { path, step, message: String(problem) };
      // Nothing is shown yet: the drive list gives a place to go on from.
      if (!listing && path !== null) {
        const drives = await api.browseList(null).catch(() => null);
        if (drives && mine === request) {
          listing = drives;
          places = drives.places;
        }
      }
    } finally {
      if (mine === request) busy = false;
    }
  }

  function goUp() {
    // A drive root's parent is the drive list.
    if (here !== null) void open(listing?.parent ?? null);
  }

  function goBack() {
    if (back.length) void open(back[back.length - 1], "back");
  }

  function goForward() {
    if (forward.length) void open(forward[0], "forward");
  }

  async function track() {
    if (here === null) return;
    try {
      sources = await api.libraryTrackFolder(here);
      notify("Folder added to the library", { tone: "ok" });
    } catch (problem) {
      notify(String(problem), { tone: "warn" });
    }
  }

  async function untrack(path: string) {
    try {
      sources = await api.libraryRemoveSource(path);
      notify("Folder untracked. Its files are still on disk.", { tone: "ok" });
    } catch (problem) {
      notify(String(problem), { tone: "warn" });
    }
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
    void open(place.path);
  }

  async function openServer(place: Place, objectId = "0", stack: { id: string; title: string }[] = []) {
    const mine = ++request;
    busy = true;
    serverError = "";
    failed = null;
    try {
      const answer = await api.dlnaBrowse(place.path, objectId, 0);
      if (mine !== request) return;
      serverMode = { description: place.path, name: place.label };
      serverRows = answer.rows;
      serverTotal = answer.total;
      serverStack = stack;
      focusIndex = answer.rows.length ? 0 : -1;
    } catch (problem) {
      if (mine === request) serverError = String(problem);
    } finally {
      if (mine === request) busy = false;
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
    if (row.kind === "folder" || row.kind === "drive") {
      void open(row.path);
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

  function rowMenu(event: MouseEvent, row: BrowseEntry, anchor?: Element | null) {
    openContextMenu(event, row.name, browseMenu(row, () => void openRow(row)), anchor);
  }

  function serverRowMenu(event: MouseEvent, row: import("../lib/api").DlnaRow, anchor?: Element | null) {
    const item = row.container
      ? { label: "Open", run: () => enterServerRow(row) }
      : { label: "Play", run: () => void playServerRow(row) };
    openContextMenu(event, row.title, [[item]], anchor);
  }

  function folderMenu(event: MouseEvent, path: string, name: string) {
    openContextMenu(event, name, browseMenu({ kind: "folder", path, name }, () => void open(path)));
  }

  // The arrow keys move a highlight, not the DOM focus: the menu key then
  // reaches the list itself and means the highlighted row.
  function listMenu(event: MouseEvent) {
    if (event.target !== event.currentTarget || !fromKeyboard(event)) return;
    const anchor = listEl?.querySelector(`[data-row="${focusIndex}"]`);
    if (serverMode) {
      const row = serverRows[focusIndex];
      if (row) serverRowMenu(event, row, anchor);
    } else if (rows[focusIndex]) {
      rowMenu(event, rows[focusIndex], anchor);
    }
  }

  function clickRow(index: number) {
    focusIndex = index;
  }

  function dblClickRow(index: number) {
    const row = rows[index];
    if (row) void openRow(row);
  }

  function showFocused() {
    listEl?.querySelector<HTMLElement>(`[data-row="${focusIndex}"]`)?.scrollIntoView?.({ block: "nearest" });
  }

  function focusRow(index: number) {
    focusIndex = Math.min(rowCount - 1, Math.max(0, index));
    void tick().then(showFocused);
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
      focusRow(focusIndex + 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      focusRow(focusIndex - 1);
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
    } else if (event.key === "Backspace" && !rowCount) {
      // G3.4: Backspace leaves an empty list only.
      event.preventDefault();
      if (serverMode) void serverUp();
      else goUp();
    } else if (event.key === "Home") {
      event.preventDefault();
      focusRow(0);
    } else if (event.key === "End") {
      event.preventDefault();
      focusRow(rowCount - 1);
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

  const icons = { drive: "monitor", folder: "folder", playlist: "chapters", media: "play" };
</script>

<Modal title="Folders" wide closeOnScrim={false}>
  <div class="browse">
    <aside class="places" aria-label="Places">
      {#each places as place (place.kind + place.path)}
        <div class="place-row">
          <button
            class="place"
            class:active={!serverMode && here !== null && samePath(here, place.path)}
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
      {#if sources.length}
        <h4 class="recent-title">Library folders</h4>
        {#each sources as source (source)}
          <button
            class="recent"
            class:active={!serverMode && here !== null && samePath(here, source)}
            title={source}
            onclick={() => void open(source)}
            oncontextmenu={(event) => folderMenu(event, source, source)}
          >{source}</button>
        {/each}
      {/if}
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
          <button class="recent" title={folder} onclick={() => void open(folder)} oncontextmenu={(event) => folderMenu(event, folder, folder)}>{folder}</button>
        {/each}
      {/if}
    </aside>

    <section class="browser">
      <div class="tools">
        <button
          class="tool"
          onclick={() => (serverMode ? void serverUp() : goUp())}
          disabled={serverMode ? !serverStack.length : here === null}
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
        <span class="working" class:on={busy} role="status">{busy ? "Working…" : ""}</span>
        <input
          class="jump"
          bind:value={jump}
          placeholder="Go to a folder…"
          aria-label="Go to a folder"
          onkeydown={(event) => {
            if (event.key === "Enter" && jump.trim()) {
              event.preventDefault();
              // File Explorer's "Copy as path" puts quotes around the path.
              void open(jump.trim().replace(/^"|"$/g, ""));
            }
          }}
        />
      </div>

      <div class="tools where">
        <div class="path" bind:this={pathEl} title={serverMode ? serverMode.description : listing?.path ?? ""}>
          {#if serverMode}
            <button class="crumb" onclick={serverRoot}>{serverMode.name}</button>
            {#each serverStack as part (part.id)}
              <span class="crumb current">{part.title}</span>
            {/each}
          {:else if listing?.drives}
            <span class="crumb current">This PC</span>
          {:else}
            <button class="crumb" onclick={() => void open(null)}>This PC</button>
            {#each parts as part (part.path)}
              <button
                class="crumb"
                class:current={part === parts[parts.length - 1]}
                aria-current={part === parts[parts.length - 1] ? "location" : undefined}
                onclick={() => void open(part.path)}
              >{part.label}</button>
            {/each}
          {/if}
        </div>
        {#if !serverMode && here !== null}
          {#if !trackedBy}
            <button class="btn small" onclick={() => void track()}>Add to library</button>
          {:else if samePath(trackedBy, here)}
            <button
              class="btn small ghost"
              title="Takes the folder out of the library. The files stay on disk, and your matches come back if you add it again."
              onclick={() => void untrack(here)}
            >Untrack folder</button>
          {:else}
            <span class="covered" title={`Part of ${trackedBy}`}>In the library</span>
          {/if}
        {/if}
      </div>

      {#if failed}
        <div class="browse-error" role="alert">
          <span>Could not open <strong>{failed.path ?? "This PC"}</strong>. {failed.message}</span>
          <button class="btn small" onclick={() => failed && void open(failed.path, failed.step)}>Try again</button>
        </div>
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
        oncontextmenu={listMenu}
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
              oncontextmenu={(event) => serverRowMenu(event, row)}
              onfocus={() => (focusIndex = index)}
            >
              <span class="glyph {row.container ? "folder" : "media"}"><Icon name={row.container ? "folder" : "play"} size={15} /></span>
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
              oncontextmenu={(event) => rowMenu(event, row)}
              onfocus={() => (focusIndex = index)}
            >
              <span class="glyph {row.kind}"><Icon name={icons[row.kind]} size={15} /></span>
              <span class="name">{row.name}</span>
              <span class="kind">{kindLabel(row.kind)}</span>
              <span class="size">{formatSize(row.size)}</span>
              <span class="when">{formatWhen(row.modified)}</span>
            </button>
          {/each}
          {#if listing && !rows.length && !busy}
            <div class="empty-notice">
              <p>{listing.drives ? "No drives were found." : "Nothing to play here. This folder has no folders or media files."}</p>
              {#if here !== null}<button class="btn small" onclick={goUp}>Go up one folder</button>{/if}
            </div>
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
        <span class="keys">Double-click or Enter opens · ↑ ↓ move · Alt+↑ up · Alt+← back · Backspace leaves an empty list</span>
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
  .recent.active,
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
  .tools .jump {
    margin-left: auto;
  }
  .where {
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 4px 6px;
    min-height: 38px;
  }
  .covered {
    flex: none;
    font-size: 11.5px;
    opacity: 0.7;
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
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    overflow-wrap: anywhere;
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
    display: grid;
    opacity: 0.6;
  }
  .glyph.folder {
    color: var(--accent);
    opacity: 1;
  }
  .empty-notice p {
    margin: 0 0 8px;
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
