<script lang="ts">
  import Modal from "./Modal.svelte";
  import { player } from "../lib/player.svelte";
  import { closeDialog } from "../lib/state.svelte";

  let value = $state("");
  let busy = $state(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const text = value.trim();
    if (!text) return;
    busy = true;
    const dialogClosed = closeDialog;
    dialogClosed();
    await player.openLink(text);
    busy = false;
  }
</script>

<Modal title="Open a link" onclose={closeDialog}>
  <form onsubmit={submit}>
    <p>
      Paste a web stream, HLS or DASH address, an RTSP camera, or an M3U/M3U8 internet radio and
      IPTV list. A playlist opens as a channel list.
    </p>
    <input
      class="input url-input"
      type="text"
      bind:value
      placeholder="https://example.com/live.m3u8 or rtsp://camera/stream"
      aria-label="Link to open"
    />
    <p class="footnote">Ctrl+U opens this dialog. Dragging a link's file onto the window works too.</p>
    <div class="button-row" style="margin-top:16px">
      <button type="button" class="btn ghost" onclick={closeDialog}>Cancel</button>
      <button type="submit" class="btn primary" disabled={busy}>{busy ? "Opening…" : "Open"}</button>
    </div>
  </form>
</Modal>
