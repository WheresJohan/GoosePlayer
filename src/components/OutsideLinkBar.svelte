<script lang="ts">
  import { player } from "../lib/player.svelte";
  import { ui } from "../lib/state.svelte";
  import { showHost } from "../lib/outsideHost";
</script>

{#if ui.outside}
  <div class="outside" role="alert">
    <span class="outside-text"
      ><strong title={ui.outside.host}>{showHost(ui.outside.host)}</strong>
      <span class="outside-say">asked to open in your browser.</span></span
    >
    <button class="outside-open" onclick={() => void player.openWaitingOutside()}>Open in browser</button>
    <button class="outside-close" aria-label="Dismiss" onclick={() => (ui.outside = null)}>✕</button>
  </div>
{/if}

<style>
  .outside {
    position: fixed;
    left: 50%;
    top: 56px;
    transform: translateX(-50%);
    z-index: 80;
    display: flex;
    align-items: center;
    gap: 10px;
    max-width: min(560px, calc(100vw - 32px));
    padding: 10px 12px;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.16));
    border-radius: 12px;
    background: var(--panel, #161618);
    color: var(--text, #f4f4f5);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.45);
    font-size: 12.5px;
  }

  .outside-text {
    min-width: 0;
    display: grid;
    gap: 1px;
  }

  .outside-text strong {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 650;
  }

  .outside-say {
    color: var(--muted, #a7a7b0);
    font-size: 11.5px;
  }

  .outside-open,
  .outside-close {
    border: 0;
    border-radius: 8px;
    height: 28px;
    padding: 0 10px;
    font: inherit;
    cursor: pointer;
    color: inherit;
    background: var(--accent, #f5b45c);
    color: var(--on-accent);
    font-weight: 600;
  }

  .outside-close {
    background: rgba(var(--tint), 0.08);
    color: inherit;
    font-weight: 400;
  }

  .outside-open:hover {
    filter: brightness(1.08);
  }

  .outside-close:hover {
    background: rgba(var(--tint), 0.16);
  }
</style>
