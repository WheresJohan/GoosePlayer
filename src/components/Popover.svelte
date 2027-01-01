<script lang="ts">
  import type { Snippet } from "svelte";
  import { closePopover } from "../lib/state.svelte";

  let panel: HTMLDivElement;
  $effect(() => {
    if (kind !== "subtitles") return;
    // The dock can move and scale without a window resize: measure when it (or
    // the page around it) changes, and on every frame only while it animates.
    let frame = 0;
    let last = "";
    function position() {
      const dock = document.querySelector(".dock");
      const button = dock?.querySelector(".sub-btn")?.getBoundingClientRect();
      // No dock (mini player, file closed): the app.css position applies.
      let css = "";
      if (button) {
        const center = button.left + button.width / 2;
        const width = panel.offsetWidth;
        const left = Math.max(10, Math.min(center - width / 2, innerWidth - width - 10));
        const above = button.top - 10;
        const below = button.bottom + 10;
        const flip = above < 180 && innerHeight - below > above;
        const edge = flip ? `top: ${below}px; bottom: auto;` : `top: auto; bottom: ${innerHeight - above}px;`;
        css = `left: ${left}px; ${edge} max-height: ${(flip ? innerHeight - below : above) - 10}px;`;
      }
      if (css !== last) panel.style.cssText = last = css;
      cancelAnimationFrame(frame);
      if (dock?.getAnimations().length) frame = requestAnimationFrame(position);
    }
    // Watches the body because the dock itself can unmount and come back.
    const changes = new MutationObserver((records) => {
      if (records.some((r) => r.type !== "attributes" || (r.target as Element).matches(".dock"))) position();
    });
    changes.observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributeFilter: ["class", "style"],
    });
    addEventListener("resize", position);
    position();
    return () => {
      changes.disconnect();
      removeEventListener("resize", position);
      cancelAnimationFrame(frame);
    };
  });

  let {
    title,
    kind = "",
    children,
  }: { title: string; kind?: "" | "settings" | "subtitles" | "volume" | "chapters"; children: Snippet } = $props();
</script>

<div class="scrim" role="presentation" onclick={closePopover}></div>
<div bind:this={panel} class="popover {kind}" data-ui role="dialog" aria-label={title} aria-modal="false">
  <header>
    <h2>{title}</h2>
    <button class="icon-btn" onclick={closePopover} aria-label="Close">✕</button>
  </header>
  <div class="popover-body">
    {@render children()}
  </div>
</div>
