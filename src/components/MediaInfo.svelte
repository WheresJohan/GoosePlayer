<script lang="ts">
  import { player } from "../lib/player.svelte";
  import { ui } from "../lib/state.svelte";
  import { formatBitrate, formatBytes, formatChannels, formatFps, formatHz, formatTime } from "../lib/format";
  import Icon from "./Icon.svelte";

  const stats = $derived(player.stats);
  const hdr = $derived(
    !!stats && (stats.videoGamma === "pq" || stats.videoGamma === "hlg"),
  );
  const targetHdr = $derived(
    !!stats && (stats.targetGamma === "pq" || stats.targetGamma === "hlg"),
  );

  function value(input: string | number | null | undefined): string {
    if (input === null || input === undefined || input === "") return "—";
    return String(input);
  }
</script>

{#if ui.showStats}
  <aside class="mediainfo" data-ui aria-label="Media info and live stats">
    <header>
      <h2>Media info</h2>
      <button class="icon-btn" onclick={() => (ui.showStats = false)} aria-label="Close media info">
        <Icon name="close" size={13} />
      </button>
    </header>

    {#if stats}
      <div class="group">
        <h3>File</h3>
        <div class="line"><span>Name</span><b title={player.title}>{player.title || "—"}</b></div>
        <div class="line"><span>Container</span><b>{value(stats.fileFormat)}{stats.demuxer ? ` · ${stats.demuxer}` : ""}</b></div>
        <div class="line"><span>Size</span><b>{formatBytes(stats.fileSize)}</b></div>
        <div class="line"><span>Duration</span><b>{stats.duration === null ? "—" : formatTime(stats.duration)}</b></div>
      </div>

      <div class="group">
        <h3>Video</h3>
        <div class="line"><span>Codec</span><b>{value(stats.videoCodec)}</b></div>
        <div class="line"><span>Resolution</span><b>{stats.width && stats.height ? `${stats.width} × ${stats.height}` : "—"}</b></div>
        <div class="line"><span>Frame rate</span><b>{formatFps(stats.containerFps)}</b></div>
        <div class="line"><span>Display rate</span><b>{formatFps(stats.displayFps)}</b></div>
        <div class="line"><span>Bitrate</span><b>{formatBitrate(stats.videoBitrate)}</b></div>
      </div>

      <div class="group">
        <h3>Colour</h3>
        <div class="line"><span>Source</span><b class:hdr={hdr}>{value(stats.videoPrimaries)} / {value(stats.videoGamma)}{hdr ? " · HDR" : ""}</b></div>
        <div class="line"><span>Peak</span><b>{stats.videoPeak === null ? "—" : `${Math.round(stats.videoPeak)} cd/m²`}</b></div>
        <div class="line"><span>Target</span><b class:hdr={targetHdr}>{value(stats.targetPrimaries)} / {value(stats.targetGamma)}{targetHdr ? " · HDR" : ""}</b></div>
        <div class="line"><span>Target peak</span><b>{stats.targetPeak === null ? "—" : `${Math.round(stats.targetPeak)} cd/m²`}</b></div>
      </div>

      <div class="group">
        <h3>Audio</h3>
        <div class="line"><span>Codec</span><b>{value(stats.audioCodec)}</b></div>
        <div class="line"><span>Channels</span><b>{formatChannels(stats.audioChannels)}</b></div>
        <div class="line"><span>Sample rate</span><b>{formatHz(stats.audioSampleRate)}</b></div>
        <div class="line"><span>Bitrate</span><b>{formatBitrate(stats.audioBitrate)}</b></div>
      </div>

      <div class="group">
        <h3>Engine</h3>
        <div class="line"><span>Video output</span><b>{value(stats.currentVo)}</b></div>
        <div class="line"><span>Hardware decoding</span><b>{value(stats.hwdecCurrent)}</b></div>
        <div class="line"><span>GPU context</span><b>{value(stats.currentGpuContext)}</b></div>
      </div>

      <div class="group">
        <h3>Dropped frames</h3>
        <div class="line"><span>Frame drops</span><b>{value(stats.frameDrops)}</b></div>
        <div class="line"><span>Decoder drops</span><b>{value(stats.decoderDrops)}</b></div>
        <div class="line"><span>Mistimed</span><b>{stats.mistimedDrops === null ? "n/a" : stats.mistimedDrops}</b></div>
        <div class="line"><span>VO delayed</span><b>{value(stats.voDelayed)}</b></div>
      </div>

      <p class="note">Live from the engine, every second · I closes this panel</p>
    {:else}
      <p class="note">Waiting for the engine…</p>
    {/if}
  </aside>
{/if}
