<script lang="ts">
  import Icon from "./Icon.svelte";
  import { player } from "../lib/player.svelte";
  import { openDialog, ui } from "../lib/state.svelte";
</script>

<div class="empty" data-ui>
  {#if ui.dropActive}
    <div class="empty-drop">Drop to play</div>
  {/if}

  <div class="empty-body">
    <h1>Your files.<br />One clean player.</h1>
    <p class="lede">
      Play any video or audio file with the picture edge to edge, a dock that gets out of the way,
      and the controls you already know. Nothing to set up.
    </p>
    <div class="empty-actions">
      <button class="btn primary" onclick={() => player.openFileDialog()}>
        <Icon name="folder" size={17} /> Open a file
      </button>
      <button class="btn" onclick={() => openDialog("openUrl")}>
        <Icon name="link" size={17} /> Open a link
      </button>
      <button class="btn" onclick={() => openDialog("shortcuts")}>
        <Icon name="keyboard" size={17} /> See shortcuts
      </button>
    </div>
  </div>

  <div class="empty-foot">
    <span class="key"><kbd>Ctrl</kbd><kbd>O</kbd> open</span>
    <span class="key"><kbd>Ctrl</kbd><kbd>U</kbd> link</span>
    <span class="key"><kbd>?</kbd> shortcuts</span>
    <span>Drag a file anywhere onto this window</span>
  </div>
</div>
