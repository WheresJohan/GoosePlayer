<script lang="ts">
  import { player } from "../lib/player.svelte";
  import type { DockTheme } from "../lib/types";

  const themes: { value: DockTheme; label: string }[] = [
    { value: "minimal", label: "Minimal" },
    { value: "classic", label: "Classic" },
  ];
</script>

<div class="row">
  <span class="row-label">Dock theme</span>
  <div class="row-control">
    <div class="segmented" role="group" aria-label="Dock theme">
      {#each themes as { value, label } (value)}
        <button
          class:on={player.settings.dockTheme === value}
          aria-pressed={player.settings.dockTheme === value}
          onclick={() => player.patchSettings({ dockTheme: value })}
        >{label}</button>
      {/each}
    </div>
  </div>
</div>
