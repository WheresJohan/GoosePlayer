<script lang="ts">
  import { player } from "../lib/player.svelte";
  import { api } from "../lib/api";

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
</script>

<header class="yt-bar" data-ui data-tauri-drag-region aria-label="YouTube view controls">
  <button class="yt-back" onclick={() => void player.closeYoutube()} aria-label="Back to player (Ctrl+Y)">
    <span aria-hidden="true">←</span> Player
  </button>
  <button class="yt-back" onclick={() => void player.goHome()} aria-label="Home (start screen)" title="Home">
    Home
  </button>
  <div class="yt-nav" role="group" aria-label="YouTube page history">
    <button onclick={() => void api.youtubeHistory("back")} aria-label="YouTube page back" title="Back (Alt+Left)">‹</button>
    <button onclick={() => void api.youtubeHistory("forward")} aria-label="YouTube page forward" title="Forward (Alt+Right)">›</button>
    <button onclick={() => void api.youtubeHistory("reload")} aria-label="Reload YouTube page" title="Reload">⟳</button>
  </div>
  <span class="yt-title" title={player.youtubeTitle}>{player.youtubeTitle || "YouTube"}</span>
  {#if host(player.youtubeUrl)}
    <span class="yt-host" class:outside={!onYouTube(player.youtubeUrl)}>{host(player.youtubeUrl)}</span>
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
</style>
