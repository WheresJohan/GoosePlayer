<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { player } from "../lib/player.svelte";
  import { api } from "../lib/api";
  import Icon from "./Icon.svelte";
  import { isYouTubeWatchUrl } from "../lib/queue";

  function host(url: string): string {
    try {
      const page = new URL(url);
      // Without a network the view shows its own error page, which has no host.
      return /^https?:$/.test(page.protocol) ? page.host : "";
    } catch {
      return "";
    }
  }

  function onYouTube(url: string): boolean {
    const name = host(url).toLowerCase();
    return name === "youtube.com" || name.endsWith(".youtube.com") || name === "youtu.be";
  }

  // The native view covers everything below this strip, so the strip is the
  // only place the window can be dragged from while YouTube is open. Drag
  // from the bar itself, at the press, like a title bar; buttons keep their
  // clicks, and the mouse back/forward buttons walk the page history.
  function onBarPointerDown(event: PointerEvent) {
    if (event.button === 3 || event.button === 4) {
      void api.youtubeHistory(event.button === 3 ? "back" : "forward");
      return;
    }
    if (event.button !== 0) return;
    if ((event.target as HTMLElement | null)?.closest?.("button")) return;
    void getCurrentWindow().startDragging().catch(() => undefined);
  }
</script>

<header class="yt-bar" data-ui data-tauri-drag-region role="toolbar" tabindex="-1" aria-label="YouTube view controls" onpointerdown={onBarPointerDown}>
  <button class="yt-back" onclick={() => void player.closeYoutube()} aria-label="Back to player (Ctrl+Y)">
    <span aria-hidden="true">←</span> Player
  </button>
  <div class="yt-nav" role="group" aria-label="YouTube page history">
    <button onclick={() => void api.youtubeHistory("back")} aria-label="YouTube page back" title="Back (Alt+Left)">‹</button>
    <button onclick={() => void api.youtubeHistory("forward")} aria-label="YouTube page forward" title="Forward (Alt+Right)">›</button>
    <button onclick={() => void api.youtubeHistory("reload")} aria-label="Reload YouTube page" title="Reload">⟳</button>
  </div>
  {#if player.youtubeOpen && isYouTubeWatchUrl(player.youtubeUrl)}
    <button
      class="yt-back"
      onclick={() => player.queueCurrentYouTube()}
      aria-label="Add this video to the queue"
      title="Add this video to the queue"
    >
      + Queue
    </button>
  {/if}
  <span class="yt-title" title={player.youtubeTitle}>{player.youtubeTitle || "YouTube"}</span>
  {#if host(player.youtubeUrl)}
    <span class="yt-host" class:outside={!onYouTube(player.youtubeUrl)}>{host(player.youtubeUrl)}</span>
  {/if}
  {#if player.settings.borderless}
    <div class="yt-window">
      <button class="icon-btn" onclick={() => void player.minimize()} aria-label="Minimise">
        <Icon name="minimize" size={16} />
      </button>
      <button class="icon-btn" onclick={() => void player.toggleMaximize()} aria-label="Maximise or restore">
        <Icon name="maximize" size={16} />
      </button>
      <button class="icon-btn" onclick={() => void player.quit()} aria-label="Close GoosePlayer">
        <Icon name="close" size={16} />
      </button>
    </div>
  {/if}
</header>

<style>
  .yt-bar {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    height: 44px;
    z-index: 60;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    background: var(--panel, #161618);
    color: var(--text, #f4f4f5);
    border-bottom: 1px solid var(--line, rgba(255, 255, 255, 0.14));
  }

  .yt-back,
  .yt-nav button {
    border: 0;
    background: rgba(var(--tint), 0.08);
    color: inherit;
    border-radius: 8px;
    min-width: 32px;
    height: 30px;
    padding: 0 10px;
    font: inherit;
    cursor: pointer;
  }

  .yt-back:hover,
  .yt-nav button:hover {
    background: rgba(var(--tint), 0.16);
  }

  .yt-nav {
    display: flex;
    gap: 4px;
  }

  .yt-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: 12.5px;
  }

  .yt-host {
    color: var(--muted, #a7a7b0);
    font-size: 11.5px;
  }

  .yt-host.outside {
    color: var(--text, #f4f4f5);
  }

  .yt-window {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }

  .yt-window .icon-btn {
    width: 30px;
    height: 30px;
    color: inherit;
  }
</style>
