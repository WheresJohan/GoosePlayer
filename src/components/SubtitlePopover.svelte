<script lang="ts">
  import { player } from "../lib/player.svelte";
  import { ui, closePopover } from "../lib/state.svelte";
  import { formatDelay } from "../lib/format";
  import { isPictureSubtitle } from "../lib/subtitles";
  import Popover from "./Popover.svelte";
</script>

<Popover title="Subtitles" kind="subtitles">
  <p class="hint">Subtitle files next to the video load automatically.</p>
  <div class="list">
    <button class:on={!player.selectedSubtitle} onclick={() => void player.setSubtitleTrack("no")}>
      <span>Off</span>
    </button>
    {#each player.subtitleTracks as track (track.id)}
      <button class:on={track.selected} onclick={() => void player.setSubtitleTrack(track.id)}>
        <span>{track.title || track.lang || `Subtitle ${track.id}`}</span>
        <span class="meta">{track.lang}{track.external ? " · external" : ""}</span>
      </button>
    {/each}
  </div>
  {#if player.subtitleTracks.length === 0}
    <p class="empty-note">No subtitle tracks in this file yet.</p>
  {/if}

  {#if player.subtitleTracks.some((track) => isPictureSubtitle(track))}
    <div class="picture-convert">
      <p class="hint">Picture subtitles (PGS, VobSub, DVB) can be read into a text track once.</p>
      {#each player.subtitleTracks.filter((track) => isPictureSubtitle(track)) as track (track.id)}
        <button
          class="btn small"
          disabled={player.pictureSubs.running}
          onclick={() => void player.convertPictureSubtitle(track)}
        >
          Convert “{track.title || track.lang || `Subtitle ${track.id}`}” to text
        </button>
      {/each}
      {#if player.pictureSubs.running}
        <progress max="1" value={player.pictureSubs.progress} style="width:100%"></progress>
        <button class="btn small ghost" onclick={() => void player.cancelPictureConversion()}>Cancel</button>
      {/if}
      {#if player.pictureSubs.message}
        <p class="hint" role="status">{player.pictureSubs.message}</p>
      {/if}
    </div>
  {/if}

  <div class="row">
    <span class="row-label">Delay</span>
    <div class="row-control">
      <button class="btn small" onclick={() => void player.adjustSubtitleDelay(-0.1)}>−100 ms</button>
      <span class="row-value">{formatDelay(player.subDelay, 100)}</span>
      <button class="btn small" onclick={() => void player.adjustSubtitleDelay(0.1)}>+100 ms</button>
      <button class="btn small ghost" onclick={() => void player.setSubtitleDelay(0)}>Reset</button>
    </div>
  </div>

  <div class="button-row" style="margin-top:10px">
    <button class="btn small" onclick={() => void player.loadSubtitleFile()}>Load subtitle file…</button>
    <button
      class="btn small"
      onclick={() => {
        closePopover();
        ui.settingsSection = "subtitles";
        ui.popover = "settings";
      }}
    >
      Style…
    </button>
  </div>
</Popover>
