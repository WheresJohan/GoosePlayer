<script lang="ts">
  import { player } from "../lib/player.svelte";
  import Popover from "./Popover.svelte";

  function setVolume(value: number, persist: boolean) {
    void player.setVolume(value, persist);
  }
</script>

<Popover title="Volume" kind="volume">
  <div class="range-row">
    <span>Level</span>
    <output>{Math.round(player.volume)}%{player.volume > 100 ? " boost" : ""}</output>
    <input
      type="range"
      min="0"
      max="200"
      step="1"
      value={player.volume}
      aria-label="Volume"
      oninput={(event) => setVolume(Number((event.currentTarget as HTMLInputElement).value), false)}
      onchange={(event) => setVolume(Number((event.currentTarget as HTMLInputElement).value), true)}
    />
  </div>
  <div class="button-row" style="margin-top:10px">
    <button class="btn small" onclick={() => void player.toggleMute()}>{player.muted ? "Unmute" : "Mute"}</button>
    <button class="btn small" class:primary={player.nightMode} onclick={() => void player.toggleNightMode()}>
      Night mode
    </button>
  </div>
  <p class="footnote">Volume goes up to 200%. Night mode evens out loud and quiet parts.</p>
</Popover>
