<script lang="ts">
  import { tick } from "svelte";
  import { rovingMove } from "../lib/a11y";
  import { closeContextMenu, contextMenu, type MenuItem } from "../lib/contextMenu.svelte";

  const EDGE = 8;
  let menuEl = $state<HTMLDivElement | null>(null);
  let left = $state(0);
  let top = $state(0);

  const menu = $derived(contextMenu.current);

  function enabledItems(): HTMLElement[] {
    return Array.from(menuEl?.querySelectorAll<HTMLElement>("[role='menuitem']:not(:disabled)") ?? []);
  }

  $effect(() => {
    if (!menu || !menuEl) return;
    // Keep the whole menu inside the window.
    left = Math.max(EDGE, Math.min(menu.x, window.innerWidth - menuEl.offsetWidth - EDGE));
    top = Math.max(EDGE, Math.min(menu.y, window.innerHeight - menuEl.offsetHeight - EDGE));
    (enabledItems()[0] ?? menuEl).focus({ preventScroll: true });
  });

  function choose(item: MenuItem) {
    closeContextMenu();
    item.run();
  }

  // On the window's capture phase, so no player shortcut and no dialog behind
  // the menu sees a key while the menu is open.
  function onKey(event: KeyboardEvent) {
    if (!menu) return;
    event.stopPropagation();
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      closeContextMenu();
      return;
    }
    const items = enabledItems();
    const at = items.indexOf(document.activeElement as HTMLElement);
    const next = rovingMove(event.key, at, items.length, "vertical");
    if (next === null) return;
    event.preventDefault();
    items[next]?.focus();
  }

  /** A right-click elsewhere moves the menu to the item under the pointer. */
  async function onScrimMenu(event: MouseEvent) {
    event.preventDefault();
    event.stopPropagation();
    closeContextMenu();
    await tick();
    const { clientX, clientY, button } = event;
    document
      .elementFromPoint?.(clientX, clientY)
      ?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX, clientY, button }));
  }
</script>

<svelte:window
  onkeydowncapture={onKey}
  onblur={() => menu && closeContextMenu()}
  onresize={() => menu && closeContextMenu()}
/>

{#if menu}
  <!-- The layer takes the dismissing click, so nothing under it reacts. -->
  <div
    class="menu-layer"
    data-ui
    role="presentation"
    onclick={closeContextMenu}
    oncontextmenu={onScrimMenu}
    onwheel={closeContextMenu}
  ></div>
  <div
    class="context-menu"
    data-ui
    role="menu"
    aria-label={`Actions for ${menu.label}`}
    tabindex="-1"
    bind:this={menuEl}
    style:left={`${left}px`}
    style:top={`${top}px`}
    oncontextmenu={(event) => event.preventDefault()}
  >
    {#each menu.groups as group, index (index)}
      {#if index > 0}<div class="line" role="separator"></div>{/if}
      {#each group as item (item.label)}
        <button
          role="menuitem"
          tabindex="-1"
          disabled={item.disabled}
          onclick={() => choose(item)}
          onpointermove={(event) => event.currentTarget.focus({ preventScroll: true })}
        >{item.label}</button>
      {/each}
    {/each}
  </div>
{/if}

<style>
  /* Above the dialogs, the drawer and the toasts. */
  .menu-layer {
    position: fixed;
    inset: 0;
    z-index: 110;
  }
  .context-menu {
    position: fixed;
    z-index: 111;
    min-width: 180px;
    max-width: calc(100vw - 16px);
    max-height: calc(100vh - 16px);
    overflow-y: auto;
    padding: 5px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    color: var(--text);
    box-shadow: 0 12px 36px rgba(0, 0, 0, 0.45);
    outline: none;
  }
  button {
    display: block;
    width: 100%;
    padding: 7px 10px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    text-align: left;
    font-size: 13px;
  }
  button:focus {
    background: rgba(var(--tint), 0.12);
    outline: none;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .line {
    height: 1px;
    margin: 5px 4px;
    background: var(--line);
  }
</style>
