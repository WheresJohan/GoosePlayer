<script lang="ts">
  import { ui } from "../lib/state.svelte";
  import { player } from "../lib/player.svelte";
</script>

{#if ui.countdown}
  <aside class="countdown" data-ui aria-label="Next file">
    <div class="ring" style:--t={ui.countdown.seconds / 10}><span>{ui.countdown.seconds}</span></div>
    <div class="info">
      <small>Up next</small>
      <strong title={ui.countdown.name}>{ui.countdown.name}</strong>
      <div class="actions" style="margin-top:8px">
        <button class="btn primary" onclick={() => void player.playNextNow()}>Play now</button>
        <button class="btn ghost" onclick={() => player.cancelCountdown()}>Cancel</button>
      </div>
    </div>
  </aside>
{/if}
