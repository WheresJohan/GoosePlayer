<script lang="ts">
  import type { Snippet } from "svelte";

  const gooseIcon = new URL("../lib/assets/gooseplayer-icon.svg", import.meta.url).href;

  export interface ContinueWatchingItem {
    id: string;
    title: string;
    /** 0–1 fraction watched. */
    progress: number;
    /** Optional seconds left / total for a readable label. */
    positionLabel?: string;
    /** Optional backdrop image URL. */
    backdrop?: string;
    /** Optional last-played label, e.g. "Yesterday". */
    sublabel?: string;
  }

  interface Props {
    items?: ContinueWatchingItem[];
    /** Cinema backdrop image URL shown behind the title. */
    backdrop?: string;
    /** Fired when a Continue watching tile is activated. */
    onresume?: (id: string) => void;
    /** Fired by a right-click or the menu key on a Continue watching tile. */
    onitemmenu?: (event: MouseEvent, id: string) => void;
    /** Fired by the Open file / Open link / Shortcuts nav actions. */
    onopenFile?: () => void;
    onopenLink?: () => void;
    /** G3.1: the folder browser. */
    onopenFolders?: () => void;
    /** G4.7: the video library. */
    onopenLibrary?: () => void;
    onshortcuts?: () => void;
    onyoutube?: () => void;
    /** P6.3: the full Settings page, from the top bar and Ctrl+Q. */
    onsettings?: () => void;
    /** Optional window buttons for a borderless title bar. */
    onminimize?: () => void;
    onmaximize?: () => void;
    onclose?: () => void;
    toasts?: Snippet;
  }

  let {
    items = [],
    backdrop = "",
    onresume = () => {},
    onitemmenu = () => {},
    onopenFile = () => {},
    onopenLink = () => {},
    onopenFolders = () => {},
    onopenLibrary = () => {},
    onshortcuts = () => {},
    onyoutube = () => {},
    onsettings = () => {},
    onminimize,
    onmaximize,
    onclose,
    toasts,
  }: Props = $props();

  // P6.1/P6.2: one source of truth — are there recent videos?
  const hasRecents = $derived(items.length > 0);

  function clampProgress(value: number): number {
    if (!Number.isFinite(value)) return 0;
    return Math.min(1, Math.max(0, value));
  }

  // P6.5: a vertical wheel over the recent-videos row scrolls it sideways.
  // A touchpad's own horizontal gesture (deltaX) is left alone; the step is
  // converted from the event's own unit; the row takes the event only when the
  // scroll position would actually change in that direction, so a row already
  // at its edge never swallows the page's own vertical scroll. Reduced motion
  // is not smoothed.
  function wheelRow(event: WheelEvent) {
    const row = event.currentTarget as HTMLElement | null;
    if (!row) return;
    if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;
    const delta =
      event.deltaMode === 1
        ? event.deltaY * 16
        : event.deltaMode === 2
          ? event.deltaY * row.clientHeight
          : event.deltaY;
    const max = row.scrollWidth - row.clientWidth;
    if (max <= 0) return;
    const target = Math.min(max, Math.max(0, row.scrollLeft + delta));
    if (target === row.scrollLeft) return;
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    row.scrollBy({ left: target - row.scrollLeft, behavior: reduce ? "instant" : "smooth" });
    event.preventDefault();
  }

</script>

<div
  class="start"
  class:has-backdrop={!!backdrop}
  style={backdrop ? `--backdrop: url("${backdrop.replace(/"/g, "%22")}")` : undefined}
  data-tauri-drag-region
  role="region"
  aria-label="GoosePlayer start screen"
>
  <nav class="start-nav" data-tauri-drag-region aria-label="Start screen">
    <div class="brand">
      <img class="brand-logo" src={gooseIcon} alt="" aria-hidden="true" draggable="false" />
      <span>GoosePlayer</span>
    </div>
    <div class="nav-actions">
      <!-- P6.1: with no recents the card below carries Open file / Folders /
           Library / Open link, so the four top-bar twins step aside; YouTube,
           Shortcuts, Settings and the window buttons always stay. -->
      {#if hasRecents}
        <button class="btn ghost" onclick={onopenFile}>Open file</button>
        <button class="btn ghost" onclick={onopenFolders}>Folders</button>
        <button class="btn ghost" onclick={onopenLibrary}>Library</button>
        <button class="btn ghost" onclick={onopenLink}>Open link</button>
      {/if}
      <button class="btn ghost" onclick={onyoutube} aria-label="YouTube">YouTube</button>
      <button class="btn ghost" onclick={onshortcuts} aria-label="Keyboard shortcuts">Shortcuts</button>
      <button class="btn ghost" onclick={onsettings} aria-label="Settings">Settings</button>
      {#if onminimize || onmaximize || onclose}
        <div class="window-actions" role="group" aria-label="Window controls">
          {#if onminimize}<button class="icon-btn" aria-label="Minimize window" onclick={onminimize}>—</button>{/if}
          {#if onmaximize}<button class="icon-btn" aria-label="Maximize window" onclick={onmaximize}>□</button>{/if}
          {#if onclose}<button class="icon-btn" aria-label="Close window" onclick={onclose}>✕</button>{/if}
        </div>
      {/if}
    </div>
  </nav>

  <main class="start-main" data-tauri-drag-region>
    <div class="start-hero" data-tauri-drag-region>
      <h1>{hasRecents ? "Continue watching" : "Start watching"}</h1>
      <p>Pick up where you left off. Or open something new.</p>
    </div>

    {#if items.length === 0}
      <div class="start-empty" role="status">
        <h2>Nothing here yet</h2>
        <p>Files you play will show up here with their progress.</p>
        <div class="start-actions">
          <button class="btn primary" onclick={onopenFile}>Open a file</button>
          <button class="btn" onclick={onopenFolders}>Browse folders</button>
          <button class="btn" onclick={onopenLibrary}>Library</button>
          <button class="btn" onclick={onopenLink}>Open a link</button>
        </div>
      </div>
    {:else}
      <div class="tile-row" role="list" aria-label="Recently played" onwheel={wheelRow}>
        {#each items as item (item.id)}
          <div role="listitem">
            <button
              class="tile"
              aria-label={`Resume ${item.title}${item.positionLabel ? `, ${item.positionLabel}` : ""}`}
              onclick={() => onresume(item.id)}
              oncontextmenu={(event) => onitemmenu(event, item.id)}
            >
              <div class="tile-picture" style={item.backdrop ? `--tile-backdrop: url("${item.backdrop.replace(/"/g, "%22")}")` : undefined}>
                <span class="tile-play" aria-hidden="true">▶</span>
              </div>
              <div class="tile-text">
                <strong title={item.title}>{item.title}</strong>
                {#if item.sublabel || item.positionLabel}
                  <small>{item.sublabel ?? ""}{item.sublabel && item.positionLabel ? " · " : ""}{item.positionLabel ?? ""}</small>
                {/if}
              </div>
              <div
                class="tile-progress"
                role="progressbar"
                aria-label={`Progress for ${item.title}`}
                aria-valuemin="0"
                aria-valuemax="100"
                aria-valuenow={Math.round(clampProgress(item.progress) * 100)}
              >
                <i style={`width:${(clampProgress(item.progress) * 100).toFixed(1)}%`}></i>
              </div>
            </button>
          </div>
        {/each}
      </div>
    {/if}
  </main>

  <footer class="start-foot">
    <span><kbd>Ctrl</kbd><kbd>K</kbd> commands</span>
    <span><kbd>Q</kbd> quick settings</span>
    <span>Drag a file anywhere onto the window</span>
  </footer>
  {@render toasts?.()}
</div>

<style>
  .start {
    /* The app already fills the window. Keep toasts in its overlay stack. */
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    color: var(--text, #f4f4f5);
    background:
      radial-gradient(90% 100% at 75% 8%, color-mix(in srgb, var(--accent, #f5b45c) 22%, transparent), transparent 60%),
      radial-gradient(70% 90% at 12% 18%, rgba(124, 196, 255, 0.12), transparent 55%),
      linear-gradient(to top, var(--start-fade, rgba(0, 0, 0, 0.6)), transparent 55%),
      var(--bg, #0b0b0c);
    overflow-y: auto;
  }

  /* Light theme: no black fade, the dark text would sink into it. */
  :global([data-theme="light"]) .start {
    --start-fade: transparent;
  }

  .start.has-backdrop::before {
    content: "";
    position: absolute;
    inset: 0;
    background-image: var(--backdrop);
    background-size: cover;
    background-position: center;
    opacity: 0.32;
    filter: blur(4px);
    pointer-events: none;
  }

  .start-nav, .start-main, .start-foot {
    position: relative;
  }

  .start-nav {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 18px 26px;
    flex: none;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 17px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }

  .brand-logo {
    width: 69px;
    height: 30px;
    flex: none;
    object-fit: contain;
    filter: var(--goose-ink) drop-shadow(0 0 8px #f5a23f);
  }

  .nav-actions,
  .window-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .nav-actions {
    flex-wrap: wrap;
    justify-content: flex-end;
    white-space: nowrap;
  }

  .btn {
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    background: var(--panel-2, #202024);
    color: inherit;
    border-radius: 10px;
    padding: 8px 13px;
    font-size: 13px;
  }

  .btn.ghost {
    background: transparent;
  }

  .btn.primary {
    background: var(--accent, #f5b45c);
    border-color: transparent;
    color: var(--on-accent, #111111);
    font-weight: 600;
  }

  .icon-btn {
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: inherit;
  }

  .icon-btn:hover {
    background: var(--panel-2, #202024);
  }

  .start-main {
    flex: 1;
    display: flex;
    flex-direction: column;
    /* Safe centering: when a short window makes the content taller than
       the row area, plain centering clips the top above the scroll
       origin; `safe` falls back to start alignment so every tile stays
       reachable by scrolling. */
    justify-content: safe center;
    gap: 22px;
    padding: 30px clamp(24px, 6vw, 90px);
    min-height: 0;
  }

  .start-hero h1 {
    margin: 0 0 6px;
    font-size: clamp(38px, 6vw, 64px);
    font-weight: 680;
    letter-spacing: -0.045em;
    line-height: 1.02;
  }

  .start-hero p {
    margin: 0;
    color: var(--muted, #a7a7b0);
    font-size: 15px;
  }

  .tile-row {
    display: flex;
    gap: 16px;
    overflow-x: auto;
    padding: 6px 2px 14px;
    scroll-snap-type: x proximity;
  }

  .tile-row > div {
    flex: 0 0 clamp(220px, 26vw, 320px);
    scroll-snap-align: start;
  }

  .tile {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 0;
    border: 0;
    background: transparent;
    color: inherit;
    text-align: left;
  }

  .tile-picture {
    position: relative;
    aspect-ratio: 16 / 9;
    border-radius: 12px;
    overflow: hidden;
    background:
      var(--tile-backdrop, linear-gradient(135deg, var(--panel-2, #202024), var(--panel, #161618)))
      center / cover;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
  }

  .tile-play {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    font-size: 24px;
    color: #fff;
    background: rgba(0, 0, 0, 0.28);
    opacity: 0;
    transition: opacity 140ms ease;
  }

  .tile:hover .tile-play,
  .tile:focus-visible .tile-play {
    opacity: 1;
  }

  .tile-text {
    display: grid;
    gap: 2px;
    min-width: 0;
  }

  .tile-text strong {
    font-size: 14px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .tile-text small {
    color: var(--muted, #a7a7b0);
    font-size: 12px;
  }

  .tile-progress {
    height: 4px;
    border-radius: 999px;
    background: var(--line, rgba(255, 255, 255, 0.14));
    overflow: hidden;
  }

  .tile-progress i {
    display: block;
    height: 100%;
    background: var(--accent, #f5b45c);
  }

  .start-empty {
    border: 1px dashed var(--line, rgba(255, 255, 255, 0.14));
    border-radius: 20px;
    padding: 42px 28px;
    max-width: 560px;
    text-align: center;
  }

  .start-empty h2 {
    margin: 0 0 6px;
    font-size: 20px;
  }

  .start-empty p {
    margin: 0 0 16px;
    color: var(--muted, #a7a7b0);
    font-size: 13px;
  }

  .start-actions {
    display: flex;
    gap: 10px;
    justify-content: center;
    flex-wrap: wrap;
  }

  .start-foot {
    display: flex;
    gap: 20px;
    flex-wrap: wrap;
    padding: 16px 26px 20px;
    color: var(--muted, #a7a7b0);
    font-size: 12px;
    flex: none;
  }

  .start-foot span {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  kbd {
    font-family: inherit;
    font-size: 11px;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    border-bottom-width: 2px;
    border-radius: 5px;
    padding: 3px 5px;
    background: var(--panel-2, #202024);
    color: var(--text, #f4f4f5);
  }

  @media (max-height: 460px) {
    .start-nav {
      padding: 8px 16px;
    }
    .start-main {
      padding: 10px 24px;
      gap: 10px;
      min-height: auto;
    }
    .tile-row {
      flex: none;
    }
    .tile-row > div {
      flex-basis: clamp(128px, 22vw, 180px);
    }
    .tile-picture {
      max-height: 24vh;
    }
    .start-hero h1 {
      font-size: 32px;
    }
    .start-foot {
      padding: 8px 16px 10px;
    }
  }
</style>
