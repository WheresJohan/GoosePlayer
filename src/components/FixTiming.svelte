<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { api } from "../lib/api";
  import { player } from "../lib/player.svelte";
  import { notify } from "../lib/state.svelte";

  let busy = $state(false);
  let progress = $state(0);
  let message = $state("");
  let timer: ReturnType<typeof setInterval> | null = null;

  const track = $derived(player.selectedSubtitle);
  const usable = $derived(!!track && track.external === true);

  onMount(() => {
    const run = () => void runFix();
    window.addEventListener("gp:fix-timing", run);
    return () => window.removeEventListener("gp:fix-timing", run);
  });

  onDestroy(() => {
    if (timer) clearInterval(timer);
  });

  function poll() {
    if (timer) clearInterval(timer);
    timer = setInterval(async () => {
      try {
        const s = await api.syncStatus();
        progress = s.progress;
        message = s.message;
        busy = s.running;
        if (!s.running) {
          if (timer) clearInterval(timer);
          timer = null;
        }
      } catch {
        /* closing */
      }
    }, 600);
  }

  async function runFix() {
    if (!usable) return;
    busy = true;
    progress = 0;
    message = "Listening to the file…";
    poll();
    try {
      const answer = await api.fixTiming();
      message = answer.message;
      if (answer.matched) {
        notify(answer.message, {
          tone: "ok",
          ms: 8000,
          action: {
            label: "Undo",
            run: () => {
              void api.restoreTiming(answer.beforeDelay ?? 0, answer.beforeSpeed ?? 1);
            },
          },
        });
      } else {
        notify(answer.message, { tone: "warn", ms: 7000 });
      }
    } catch (error) {
      message = String(error);
      notify(message, { tone: "warn", ms: 6000 });
    } finally {
      busy = false;
      if (timer) clearInterval(timer);
      timer = null;
    }
  }

  async function cancel() {
    await api.syncCancel().catch(() => undefined);
    busy = false;
    message = "Cancelled.";
    if (timer) clearInterval(timer);
    timer = null;
  }
</script>

<div class="button-row" style="margin-top:8px">
  <button
    class="btn small"
    disabled={!usable || busy}
    title={usable ? "" : "Only a subtitle file of its own can be re-timed."}
    onclick={() => void runFix()}
  >{busy ? "Fixing…" : "Fix timing"}</button>
  {#if busy}<button class="btn small ghost" onclick={() => void cancel()}>Cancel</button>{/if}
</div>
{#if busy}
  <progress max="1" value={progress} style="width:100%"></progress>
{/if}
{#if message}
  <p class="hint" role="status">{message}</p>
{/if}
{#if !usable}
  <p class="hint">Only a subtitle file of its own can be re-timed; a track inside the video cannot.</p>
{/if}

<style>
  .hint {
    margin: 6px 0 0;
    font-size: 12px;
    opacity: 0.75;
  }
</style>
