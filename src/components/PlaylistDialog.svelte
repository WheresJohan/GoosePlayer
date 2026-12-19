<script lang="ts">
  import Modal from "./Modal.svelte";
  import { player } from "../lib/player.svelte";
  import { closeDialog, ui } from "../lib/state.svelte";

  function play(index: number) {
    void player.playPlaylistEntry(index);
  }
</script>

<Modal title={ui.playlistTitle || "Playlist"} onclose={closeDialog}>
  <p>Pick a channel or entry. The whole list stays in the queue, so Next and Previous move through it.</p>
  <div class="list">
    {#each ui.playlist as entry, index (entry.url + index)}
      <button onclick={() => play(index)}>
        <span>{entry.name}</span>
        <span class="muted url">{entry.url}</span>
      </button>
    {/each}
  </div>
  <div class="button-row" style="margin-top:16px">
    <button class="btn ghost" onclick={closeDialog}>Cancel</button>
  </div>
</Modal>

<style>
  .url {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
