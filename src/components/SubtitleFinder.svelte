<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import type { OsRow } from "../lib/api";
  import { player } from "../lib/player.svelte";
  import { notify, openPopover, ui } from "../lib/state.svelte";

  let rows = $state<OsRow[]>([]);
  let message = $state("");
  let busy = $state(false);
  let searched = $state(false);

  // F3.4: my subtitle languages, or Windows' display language and English.
  function languages(): string[] {
    const mine = player.settings.useLanguageRules ? player.settings.subtitleLanguages : [];
    if (mine.length) return mine.slice(0, 8);
    const ui = (navigator.language || "en").slice(0, 2).toLowerCase();
    return Array.from(new Set([ui, "en"])).filter((code) => code.length >= 2);
  }

  async function search() {
    busy = true;
    message = "";
    searched = true;
    try {
      const title = player.title || player.name || null;
      const answer = await api.osSearch(title, languages());
      rows = answer.rows;
      message = answer.message;
    } catch (error) {
      rows = [];
      message = String(error);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    const run = () => {
      ui.findSubtitlesPending = false;
      void search();
    };
    window.addEventListener("gp:find-subtitles", run);
    // F-1: the first Shift+S fires before this finds a mount; run it once here.
    if (ui.findSubtitlesPending) run();
    return () => window.removeEventListener("gp:find-subtitles", run);
  });

  async function download(row: OsRow) {
    busy = true;
    try {
      const source = player.path;
      const answer = await api.osDownload(row.fileId, row.language);
      await player.rememberAddedSubtitle(source);
      notify(answer.message, { tone: "ok", ms: 6000 });
      message = answer.message;
    } catch (error) {
      notify(String(error), { tone: "warn", ms: 6000 });
      message = String(error);
    } finally {
      busy = false;
    }
  }
</script>

<div class="button-row" style="margin-top:8px">
  <button class="btn small" disabled={busy} onclick={() => void search()}>
    {busy ? "Finding…" : "Find subtitles"}
  </button>
</div>
{#if searched}
  <p class="hint" role="status">{message}</p>
  {#if message.includes("API key") || message.includes("refused")}
    <button class="btn small ghost" onclick={() => openPopover("settings", "online")}>Open Settings</button>
  {/if}
{/if}
{#if rows.length}
  <ul class="os-rows" aria-label="Subtitles found">
    {#each rows as row, index (`${row.fileId}-${index}`)}
      <li>
        <button class="btn small ghost" disabled={busy} onclick={() => void download(row)}>
          <span class="os-lang">{row.language}</span>
          <span class="os-release" title={row.release}>{row.release}</span>
          <span class="os-meta">
            {#if row.hashMatch}<span class="os-tag">matches this file</span>{/if}
            {#if row.hearingImpaired}<span class="os-tag">hearing impaired</span>{/if}
            {row.downloads} downloads
          </span>
        </button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .hint {
    margin: 6px 0;
    font-size: 12px;
    opacity: 0.75;
  }
  .os-rows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 220px;
    overflow-y: auto;
  }
  .os-rows :global(button) {
    width: 100%;
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr);
    gap: 8px;
    align-items: center;
    text-align: left;
  }
  .os-lang {
    text-transform: uppercase;
    font-size: 11px;
    opacity: 0.8;
  }
  .os-release {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .os-meta {
    grid-column: 2;
    font-size: 11px;
    opacity: 0.72;
  }
  .os-tag {
    border: 1px solid currentColor;
    border-radius: 999px;
    padding: 0 5px;
    margin-right: 4px;
    white-space: nowrap;
  }
</style>
