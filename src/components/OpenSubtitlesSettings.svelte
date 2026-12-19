<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { notify } from "../lib/state.svelte";
  import type { OsStatus } from "../lib/api";

  let key = $state("");
  let userName = $state("");
  let password = $state("");
  let status = $state<OsStatus | null>(null);
  let busy = $state(false);

  onMount(() => {
    void api.osStatus().then((value) => (status = value)).catch(() => undefined);
  });

  async function save() {
    busy = true;
    try {
      status = await api.osSave(key, userName, password);
      key = "";
      password = "";
      notify("OpenSubtitles: the key is saved.", { tone: "ok" });
    } catch (error) {
      notify(String(error), { tone: "warn" });
    } finally {
      busy = false;
    }
  }

  async function test() {
    busy = true;
    try {
      const answer = await api.osTest();
      status = await api.osStatus();
      notify(answer.message, { tone: "ok", ms: 6000 });
    } catch (error) {
      status = await api.osStatus().catch(() => status);
      notify(String(error), { tone: "warn", ms: 6000 });
    } finally {
      busy = false;
    }
  }

  async function remove() {
    busy = true;
    try {
      status = await api.osRemove();
      key = "";
      userName = "";
      password = "";
      notify("OpenSubtitles: the saved values are gone.", { tone: "ok" });
    } catch (error) {
      notify(String(error), { tone: "warn" });
    } finally {
      busy = false;
    }
  }
</script>

<div class="button-row">
  <button class="btn small" disabled={busy} onclick={() => void test()}>Test connection</button>
  <button class="btn small ghost" disabled={busy} onclick={() => void remove()}>Remove</button>
</div>
<p class="footnote">
  {#if status?.keySet}
    A key is saved{status?.userName ? ` for ${status.userName}` : ""}.{status?.lastTest ? ` Last test: ${status.lastTest}` : ""}
  {:else}
    No key yet. Create a free account and an API key on opensubtitles.com; the key is kept in Windows' Credential Manager, never in the player's files.
  {/if}
</p>
<div class="field-grid">
  <label>
    API key {#if status?.keySet}<span class="hint">saved</span>{/if}
    <input type="password" class="input" autocomplete="off" bind:value={key} placeholder={status?.keySet ? "A new key replaces the saved one" : "Paste your API key"} />
  </label>
  <label>
    User name (optional)
    <input class="input" autocomplete="off" bind:value={userName} placeholder={status?.userName ?? "Raises the daily limit"} />
  </label>
  <label>
    Password (optional)
    <input type="password" class="input" autocomplete="off" bind:value={password} placeholder="Only kept when you save it" />
  </label>
</div>
<div class="button-row">
  <button class="btn small primary" disabled={busy || key.trim().length === 0} onclick={() => void save()}>Save</button>
</div>
<p class="footnote">
  Without a login 5 subtitles a day can be downloaded; a free account raises the limit (OpenSubtitles' own pages say 20 a day, and "from 10" for a regular user).
</p>
