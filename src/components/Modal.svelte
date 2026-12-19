<script lang="ts">
  import { onMount } from "svelte";
  import type { Snippet } from "svelte";
  import { closeDialog } from "../lib/state.svelte";
  import { trapFocus } from "../lib/focus";

  let {
    title,
    children,
    onclose = closeDialog,
    closeOnScrim = true,
    wide = false,
  }: {
    title: string;
    children: Snippet;
    onclose?: () => void;
    closeOnScrim?: boolean;
    wide?: boolean;
  } = $props();

  let panel: HTMLDivElement;
  onMount(() => {
    const focusable = panel?.querySelector<HTMLElement>(
      "input, select, textarea, button:not(.icon-btn)",
    );
    (focusable ?? panel)?.focus();
  });

  function scrimClick(event: MouseEvent) {
    if (event.target === event.currentTarget && closeOnScrim) onclose();
  }
</script>

<div
  class="dialog-backdrop"
  role="presentation"
  onclick={scrimClick}
  onkeydown={(event) => {
    if (event.key === "Escape") onclose();
  }}
>
  <div class="dialog" class:wide data-ui role="dialog" aria-modal="true" aria-label={title} bind:this={panel} tabindex="-1" use:trapFocus>
    <header>
      <h2>{title}</h2>
      <button class="icon-btn" onclick={onclose} aria-label="Close">✕</button>
    </header>
    <div class="dialog-body">
      {@render children()}
    </div>
  </div>
</div>
