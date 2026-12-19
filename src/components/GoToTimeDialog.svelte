<script lang="ts">
  import Modal from "./Modal.svelte";
  import { player } from "../lib/player.svelte";
  import { closeDialog } from "../lib/state.svelte";
  import { formatTime, parseTimecode } from "../lib/format";

  let value = $state("");
  let error = $state("");

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const seconds = parseTimecode(value, player.position, player.duration);
    if (seconds === null) {
      error = "Use hh:mm:ss, mm:ss or seconds — for example 1:23:45, 12:34 or 75.";
      return;
    }
    void player.seekTo(seconds);
    closeDialog();
  }
</script>

<Modal title="Go to time" onclose={closeDialog}>
  <form onsubmit={submit}>
    <p>
      Playing {formatTime(player.position)} of {formatTime(player.duration)}. You can also type
      <b>+30</b> or <b>-15</b> to move relative to now.
    </p>
    <input
      class="input url-input"
      type="text"
      bind:value
      placeholder="1:23:45, 12:34 or 75"
      aria-label="Time to jump to"
      oninput={() => (error = "")}
    />
    {#if error}<p class="error">{error}</p>{/if}
    <div class="button-row" style="margin-top:16px">
      <button type="button" class="btn ghost" onclick={closeDialog}>Cancel</button>
      <button type="submit" class="btn primary">Go</button>
    </div>
  </form>
</Modal>
