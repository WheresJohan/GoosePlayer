<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { api } from "../lib/api";
  import { player } from "../lib/player.svelte";
  import { closeDialog, notify } from "../lib/state.svelte";
  import { formatTime } from "../lib/format";
  import Modal from "./Modal.svelte";

  let format = $state<"original" | "mp4" | "webm" | "gif">("original");
  let height = $state("source");
  let sound = $state(true);
  let gifWidth = $state(480);
  let gifFps = $state(15);
  let busy = $state(false);
  let cancelling = $state(false);
  let progress = $state(0);
  let message = $state("");
  let timer: ReturnType<typeof setInterval> | null = null;

  const start = $derived(player.abA ?? 0);
  const end = $derived(player.abB ?? 0);
  const ready = $derived(player.abA !== null && player.abB !== null && end - start >= 0.2);

  onMount(() => {
    void api
      .exportStatus()
      .then((s) => {
        busy = s.running;
        progress = s.progress;
        message = s.message;
        if (!s.running) cancelling = false;
        if (busy) poll();
      })
      .catch(() => undefined);
  });

  onDestroy(() => {
    if (timer) clearInterval(timer);
  });

  function poll() {
    if (timer) clearInterval(timer);
    timer = setInterval(async () => {
      try {
        const s = await api.exportStatus();
        progress = s.progress;
        message = s.message;
        busy = s.running;
        if (!s.running) {
          cancelling = false;
          if (timer) clearInterval(timer);
          timer = null;
          if (s.output) notify(`Clip saved: ${s.output}`, { tone: "ok", ms: 6000 });
        }
      } catch {
        /* closing */
      }
    }, 500);
  }

  async function run() {
    if (!ready) return;
    cancelling = false;
    busy = true;
    message = "Exporting…";
    progress = 0;
    try {
      const answer = await api.exportClip({
        start,
        end,
        format,
        height,
        sound,
        gifWidth: format === "gif" ? gifWidth : null,
        gifFps: format === "gif" ? gifFps : null,
      });
      message = answer.message;
      notify(answer.message, { tone: "ok", ms: 7000 });
    } catch (error) {
      message = String(error);
      notify(message, { tone: "warn", ms: 6000 });
    } finally {
      busy = false;
      cancelling = false;
      if (timer) clearInterval(timer);
      timer = null;
    }
  }

  async function cancel() {
    if (cancelling) return;
    cancelling = true;
    message = "Cancelling…";
    try {
      // Only request cancellation; the export outcome decides the final
      // message (cancel can lose to a replacement already being committed).
      await api.exportCancel();
    } catch (error) {
      cancelling = false;
      message = String(error);
      notify(message, { tone: "warn", ms: 6000 });
    }
  }

</script>

<Modal title="Export clip" onclose={closeDialog}>
  {#if !ready}
    <p class="note">Mark a start (A) and an end (B) on the timeline first. A clip needs both marks and a file on this PC.</p>
  {:else}
    <p class="note">From {formatTime(start)} to {formatTime(end)} ({Math.round((end - start) * 10) / 10} s).</p>
  {/if}
  <div class="field-grid">
    <label>
      Format
      <select class="input" bind:value={format} aria-label="Format">
        <option value="original">Original quality (MKV, no re-encoding)</option>
        <option value="mp4">MP4</option>
        <option value="webm">WebM</option>
        <option value="gif">GIF</option>
      </select>
    </label>
    {#if format === "mp4" || format === "webm"}
      <label>
        Height
        <select class="input" bind:value={height} aria-label="Height">
          <option value="source">Source</option>
          <option value="1080">1080</option>
          <option value="720">720</option>
          <option value="480">480</option>
        </select>
      </label>
      <label class="check">
        <input type="checkbox" bind:checked={sound} /> Include sound
      </label>
    {/if}
    {#if format === "gif"}
      <label>
        Width
        <select class="input" bind:value={gifWidth} aria-label="GIF width">
          <option value={320}>320</option>
          <option value={480}>480</option>
          <option value={640}>640</option>
        </select>
      </label>
      <label>
        Pictures a second
        <select class="input" bind:value={gifFps} aria-label="GIF rate">
          <option value={10}>10</option>
          <option value={15}>15</option>
          <option value={24}>24</option>
        </select>
      </label>
    {/if}
  </div>
  <p class="note">
    {#if format === "original"}
      A copy of the marked range, without re-encoding. Original quality cuts only at full pictures: it starts at the
      keyframe before the start mark, so the clip can begin a little early, and it runs to the keyframe after the end
      mark. Choose MP4 for an exact cut.
    {:else}
      The range is re-encoded. HDR is converted to SDR; Original quality keeps HDR.
    {/if}
    Subtitles are not part of the clip.
  </p>
  {#if message}<p class="note" role="status">{message}</p>{/if}
  {#if busy}
    <progress max="1" value={progress} style="width:100%"></progress>
  {/if}
  <div class="button-row">
    <button class="btn primary" disabled={!ready || busy} onclick={() => void run()}>Export…</button>
    {#if busy}
      <button class="btn" disabled={cancelling} onclick={() => void cancel()}>Cancel</button>
    {/if}
    <button class="btn ghost" onclick={closeDialog}>Close</button>
  </div>
</Modal>

<style>
  .note {
    margin: 4px 0 10px;
    font-size: 12px;
    opacity: 0.78;
  }
  .check {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 6px;
  }
</style>
