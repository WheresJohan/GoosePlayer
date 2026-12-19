<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { player } from "../lib/player.svelte";

  const directions = [
    ["n", "North"],
    ["s", "South"],
    ["e", "East"],
    ["w", "West"],
    ["ne", "NorthEast"],
    ["nw", "NorthWest"],
    ["se", "SouthEast"],
    ["sw", "SouthWest"],
  ] as const;

  function start(event: PointerEvent, direction: string) {
    if (!player.settings.borderless) return;
    event.preventDefault();
    void getCurrentWindow().startResizeDragging(direction as never).catch(() => undefined);
  }
</script>

{#if player.settings.borderless}
  {#each directions as [className, direction]}
    <div class="resize-handle {className}" onpointerdown={(event) => start(event, direction)} role="presentation"></div>
  {/each}
{/if}
