<script lang="ts">
  import { player } from "../lib/player.svelte";
  import { closePopover } from "../lib/state.svelte";
  import { formatTime } from "../lib/format";
  import Popover from "./Popover.svelte";
</script>

<Popover title="Chapters" kind="chapters">
  {#if player.chapters.length}
    <div class="list">
      {#each player.chapters as chapter, index (chapter.time)}
        <button
          class:on={player.chapter === index}
          onclick={() => {
            void player.seekTo(chapter.time + 0.05);
            closePopover();
          }}
        >
          <span>{chapter.title || `Chapter ${index + 1}`}</span>
          <span class="muted">{formatTime(chapter.time)}</span>
        </button>
      {/each}
    </div>
  {:else}
    <p class="hint">This file has no chapter marks.</p>
  {/if}
  <p class="footnote">PageUp / PageDown jump between chapters.</p>
</Popover>
