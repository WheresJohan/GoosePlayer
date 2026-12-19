<script lang="ts">
  import type { Snippet } from "svelte";
  import { closePopover } from "../lib/state.svelte";

  let {
    title,
    kind = "",
    children,
  }: { title: string; kind?: "" | "settings" | "subtitles" | "volume" | "chapters"; children: Snippet } = $props();
</script>

<div class="scrim" role="presentation" onclick={closePopover}></div>
<div class="popover {kind}" data-ui role="dialog" aria-label={title} aria-modal="false">
  <header>
    <h2>{title}</h2>
    <button class="icon-btn" onclick={closePopover} aria-label="Close">✕</button>
  </header>
  <div class="popover-body">
    {@render children()}
  </div>
</div>
