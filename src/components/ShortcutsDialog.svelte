<script lang="ts">
  import Modal from "./Modal.svelte";
  import { player } from "../lib/player.svelte";
  import { closeDialog, ui } from "../lib/state.svelte";
  import { chordParts } from "../lib/keymap";
  import type { KeyBinding } from "../lib/types";

  const groups = $derived.by(() => {
    const map = new Map<string, KeyBinding[]>();
    for (const binding of player.settings.keymap) {
      const list = map.get(binding.group) ?? [];
      list.push(binding);
      map.set(binding.group, list);
    }
    return [...map.entries()];
  });

  function startChange(binding: KeyBinding) {
    ui.captureAction = binding.action;
  }

  function clear(binding: KeyBinding) {
    void player.rebind(binding.action, "");
  }
</script>

<Modal title="Keyboard shortcuts" onclose={closeDialog}>
  <p>
    Type a key while “Press a key…” shows. Escape cancels. A key already in use is refused, so
    nothing stops working by surprise.
  </p>

  <div class="shortcut-groups">
    {#each groups as [group, bindings] (group)}
      <section class="shortcut-group">
        <h3>{group}</h3>
        {#each bindings as binding (binding.action)}
          <div class="shortcut-row" class:capturing={ui.captureAction === binding.action}>
            <span>{binding.label}</span>
            <span class="keys">
              {#if ui.captureAction === binding.action}
                <em>Press a key…</em>
              {:else if binding.chords.length === 0}
                <span style:color="var(--muted)">Not set</span>
              {:else}
                {#each binding.chords as chord (chord)}
                  <span class="kbd">
                    {#each chordParts(chord) as part (part)}<kbd>{part}</kbd>{/each}
                  </span>
                {/each}
              {/if}
            </span>
            <span class="keys">
              {#if binding.editable}
                <button class="btn small ghost" onclick={() => startChange(binding)}>Change</button>
                <button class="btn small ghost" onclick={() => clear(binding)} disabled={!binding.chords.length}>Clear</button>
              {:else}
                <span class="row-value">Fixed</span>
              {/if}
            </span>
          </div>
        {/each}
      </section>
    {/each}

    <section class="shortcut-group">
      <h3>Mouse and touch</h3>
      <ul class="gesture-list">
        <li><b>Wheel on the right half</b> changes the volume; on the left half and over the timeline it seeks.</li>
        <li><b>Click the picture</b> plays or pauses. <b>Double-click</b> toggles fullscreen.</li>
        <li><b>Drag anywhere on the picture</b> moves the window while it is windowed.</li>
        <li><b>Hold the right mouse button</b> (or the hold key) for 2× speed; release to return.</li>
        <li>On touch: tap the left or right third to skip 10 s, the middle to play or pause; double-tap for fullscreen.</li>
      </ul>
    </section>
  </div>

  <div class="button-row" style="margin-top:16px">
    <button class="btn ghost" onclick={() => void player.resetShortcuts()}>Reset all to defaults</button>
    <button class="btn primary" onclick={closeDialog}>Done</button>
  </div>
</Modal>
