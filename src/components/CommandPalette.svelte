<script lang="ts">
  import { onMount, tick } from "svelte";
  import { trapFocus } from "../lib/a11y";
  import { createRegistry, flattenGroups, groupCommands, searchCommands, type Command, type ScoredCommand } from "../lib/palette";

  interface Props {
    /** Commands to show. Pass an ordered list; ids must be unique. */
    commands?: Command[];
    /** Whether the palette is open. When false, nothing renders. */
    open?: boolean;
    /** Placeholder in the search input. */
    placeholder?: string;
    /** Fired with the chosen command id. */
    oncommand?: (id: string) => void;
    /** Fired when Esc / scrim click closes the palette. */
    onclose?: () => void;
  }

  let {
    commands = [],
    open = true,
    placeholder = "Type a command…",
    oncommand = () => {},
    onclose = () => {},
  }: Props = $props();

  let query = $state("");
  let active = $state(0);
  let inputElement: HTMLInputElement | undefined = $state();
  let listElement: HTMLDivElement | undefined = $state();

  const registry = $derived(createRegistry(commands));
  const results = $derived(searchCommands(registry, query));
  const groups = $derived(groupCommands(results));
  const flat = $derived(flattenGroups(groups));

  $effect(() => {
    // Keep the active row inside the result set when the query changes.
    const length = flat.length;
    if (active >= length) active = Math.max(0, length - 1);
  });

  onMount(() => {
    if (open) void tick().then(() => inputElement?.focus());
  });

  /** Re-focus and clear when re-opened by the integrator. */
  $effect(() => {
    if (open) {
      query = "";
      active = 0;
      void tick().then(() => inputElement?.focus());
    }
  });

  function choose(command: Command | undefined) {
    if (!command || command.enabled === false) return;
    // Close first: the command may open a window in the palette's place.
    onclose();
    oncommand(command.id);
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      onclose();
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (flat.length === 0) return;
      const delta = event.key === "ArrowDown" ? 1 : -1;
      active = (active + delta + flat.length) % flat.length;
      void tick().then(() => {
        listElement?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
      });
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      choose(flat[active]?.command);
    }
  }

  function escapeHtml(character: string): string {
    switch (character) {
      case "&":
        return "&amp;";
      case "<":
        return "&lt;";
      case ">":
        return "&gt;";
      case '"':
        return "&quot;";
      case "'":
        return "&#39;";
      default:
        return character;
    }
  }

  function highlight(command: ScoredCommand): string {
    const title = command.command.title;
    if (command.positions.length === 0) return title.replace(/[&<>"']/g, escapeHtml);
    const set = new Set(command.positions);
    let output = "";
    for (let i = 0; i < title.length; i += 1) {
      const character = escapeHtml(title[i]);
      output += set.has(i) ? `<mark>${character}</mark>` : character;
    }
    return output;
  }

  function onInput(event: Event) {
    query = (event.currentTarget as HTMLInputElement).value;
    active = 0;
  }
</script>

{#if open}
  <div class="palette-backdrop" role="presentation" onmousedown={(event) => { if (event.target === event.currentTarget) onclose(); }}>
    <div
      class="palette"
      role="dialog"
      aria-modal="true"
      aria-label="Command palette"
      tabindex="-1"
      use:trapFocus
      onkeydown={onKeydown}
    >
      <div class="palette-search">
        <span class="search-icon" aria-hidden="true">⌕</span>
        <input
          bind:this={inputElement}
          class="palette-input"
          type="text"
          role="combobox"
          aria-label="Search commands"
          aria-expanded="true"
          aria-controls="palette-results"
          autocomplete="off"
          spellcheck="false"
          {placeholder}
          value={query}
          oninput={onInput}
        />
        <kbd>Esc</kbd>
      </div>

      <div class="palette-results" id="palette-results" role="listbox" aria-label="Commands" bind:this={listElement}>
        {#if flat.length === 0}
          <p class="palette-empty" role="status">No matching commands.</p>
        {:else}
          {#each groups as group (group.name)}
            <div class="palette-group" role="group" aria-label={group.name}>
              <div class="palette-group-title">{group.name}</div>
              {#each group.commands as result (`${result.command.group ?? ""}:${result.command.id}`)}
                {@const index = flat.indexOf(result)}
                <button
                  class="palette-row"
                  class:active={index === active}
                  role="option"
                  aria-selected={index === active}
                  data-index={index}
                  id={`palette-command-${index}`}
                  aria-label={result.command.shortcut ? `${result.command.title}, ${result.command.shortcut}` : result.command.title}
                  onmousedown={(event) => event.preventDefault()}
                  onclick={() => choose(result.command)}
                  onmouseenter={() => (active = index)}
                >
                  <span class="palette-row-title">{@html highlight(result)}</span>
                  {#if result.command.shortcut}<kbd>{result.command.shortcut}</kbd>{/if}
                </button>
              {/each}
            </div>
          {/each}
        {/if}
      </div>

      <div class="palette-foot" aria-hidden="true">
        <span><kbd>↑</kbd><kbd>↓</kbd> navigate</span>
        <span><kbd>Enter</kbd> run</span>
        <span><kbd>Esc</kbd> close</span>
      </div>
    </div>
  </div>
{/if}

<style>
  .palette-backdrop {
    position: fixed;
    inset: 0;
    z-index: 80;
    background: rgba(0, 0, 0, 0.55);
    backdrop-filter: blur(3px);
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding: 12vh 20px 20px;
  }

  .palette {
    width: min(620px, 100%);
    max-height: min(560px, 76vh);
    display: flex;
    flex-direction: column;
    background: var(--panel, #161618);
    color: var(--text, #f4f4f5);
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    border-radius: 16px;
    box-shadow: 0 30px 90px rgba(0, 0, 0, 0.6);
    overflow: hidden;
  }

  .palette-search {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
    border-bottom: 1px solid var(--line, rgba(255, 255, 255, 0.14));
  }

  .search-icon {
    font-size: 20px;
    color: var(--muted, #a7a7b0);
    line-height: 1;
  }

  .palette-input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: inherit;
    font-size: 16px;
  }

  .palette-input::placeholder {
    color: var(--muted, #a7a7b0);
  }

  kbd {
    font-family: inherit;
    font-size: 11px;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    border-bottom-width: 2px;
    border-radius: 5px;
    padding: 3px 5px;
    background: var(--panel-2, #202024);
    color: var(--text, #f4f4f5);
    white-space: nowrap;
  }

  .palette-results {
    flex: 1;
    min-height: 80px;
    overflow-y: auto;
    padding: 6px;
  }

  .palette-group-title {
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.09em;
    text-transform: uppercase;
    color: var(--muted, #a7a7b0);
    padding: 10px 10px 4px;
  }

  .palette-row {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    color: inherit;
    padding: 9px 10px;
    font-size: 13.5px;
    text-align: left;
  }

  .palette-row.active {
    background: var(--accent-soft, rgba(245, 180, 92, 0.16));
    color: var(--text, #f4f4f5);
    box-shadow: inset 2px 0 0 var(--accent, #f5b45c);
  }

  .palette-row-title :global(mark) {
    background: transparent;
    color: var(--accent, #f5b45c);
    font-weight: 650;
  }

  .palette-empty {
    margin: 0;
    padding: 28px 12px;
    text-align: center;
    color: var(--muted, #a7a7b0);
    font-size: 13px;
  }

  .palette-foot {
    display: flex;
    gap: 18px;
    padding: 10px 14px;
    border-top: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    color: var(--muted, #a7a7b0);
    font-size: 11.5px;
  }

  .palette-foot span {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
</style>
