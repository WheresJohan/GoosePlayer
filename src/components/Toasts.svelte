<script lang="ts">
  import { ui, dismissToast } from "../lib/state.svelte";

  // With the native YouTube view open the page cannot draw over it, so a
  // toast is drawn inside the 44 px strip above the view instead.
  let { strip = false }: { strip?: boolean } = $props();
</script>

{#if ui.toasts.length || ui.linkWork.length}
  <div class="toasts" class:over-view={strip} aria-live="polite">
    {#if ui.linkWork.length}
      <div class="toast info" role="status">
        <div class="text">{ui.linkWork[ui.linkWork.length - 1].text}</div>
      </div>
    {/if}
    {#each ui.toasts as toast (toast.id)}
      <div class="toast {toast.tone}" role="status">
        <div class="text" title={toast.text}>
          {toast.text}
          {#if toast.detail}<span class="detail">{toast.detail}</span>{/if}
        </div>
        {#if toast.action}
          <button
            class="action"
            onclick={() => {
              toast.action?.run();
              dismissToast(toast.id);
            }}
          >
            {toast.action.label}
          </button>
        {/if}
        <button class="close" onclick={() => dismissToast(toast.id)} aria-label="Dismiss">
          ✕
        </button>
      </div>
    {/each}
  </div>
{/if}
