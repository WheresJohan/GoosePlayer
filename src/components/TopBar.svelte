<script lang="ts">
  import Icon from "./Icon.svelte";
  import { player } from "../lib/player.svelte";
  import { openPopover, ui } from "../lib/state.svelte";
</script>

<header class="topbar" class:visible={ui.controlsVisible || ui.pinned} data-ui data-tauri-drag-region>
  <div class="now-playing" data-tauri-drag-region>
    <strong>{player.title || player.name || "GoosePlayer"}</strong>
    {#if player.hasFile}
      <span class="chapter">
        {#if player.chapterTitle}{player.chapterTitle} · {/if}
        {#if player.queue.length > 1}{player.queueIndex + 1} of {player.queue.length} · {/if}
        {player.loading ? "Loading" : player.paused ? "Paused" : "Playing"}
      </span>
    {/if}
  </div>
  <div class="top-actions">
    {#if player.hasFile}
      <button class="icon-btn" onclick={() => void player.goHome()} aria-label="Home (start screen)" title="Home">
        <Icon name="home" />
      </button>
      <button class="icon-btn" onclick={() => openPopover("chapters")} aria-label="Chapters" title="Chapters (PageUp / PageDown)">
        <Icon name="chapters" />
      </button>
      <button class="icon-btn" onclick={() => player.toggleStats()} aria-label="Media info and live stats" title="Media info (I)">
        <Icon name="info" />
      </button>
    {/if}
    <button class="icon-btn" onclick={() => void player.openFileDialog()} aria-label="Open another file" title="Open file (Ctrl+O)">
      <Icon name="folder" />
    </button>
    {#if player.settings.borderless}
      <button class="icon-btn" onclick={() => void player.minimize()} aria-label="Minimise">
        <Icon name="minimize" size={18} />
      </button>
      <button class="icon-btn" onclick={() => void player.toggleMaximize()} aria-label="Maximise or restore">
        <Icon name="maximize" size={18} />
      </button>
      <button class="icon-btn" onclick={() => void player.quit()} aria-label="Close GoosePlayer">
        <Icon name="close" size={18} />
      </button>
    {/if}
  </div>
</header>
