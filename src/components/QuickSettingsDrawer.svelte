<script lang="ts">
  import { trapFocus, trackLabel } from "../lib/a11y";
  import type { AlwaysOnTop, ThemeMode, Track } from "../lib/types";
  import SubtitleFinder from "./SubtitleFinder.svelte";
  import FixTiming from "./FixTiming.svelte";

  interface Props {
    open?: boolean;
    /** Playback speed, 0.25–4. */
    speed?: number;
    audioTracks?: Track[];
    subtitleTracks?: Track[];
    selectedAudioId?: number | null;
    /** Subtitle id, or "no" for off. */
    selectedSubtitleId?: number | string | null;
    aspect?: string;
    nightMode?: boolean;
    theme?: ThemeMode;
    alwaysOnTop?: AlwaysOnTop;
    /** A6: the border glow strength, "off" or one of three. */
    ambientGlow?: "off" | "soft" | "medium" | "strong";
    /** D3: the upscaling preset name. */
    upscalePreset?: "off" | "sharpen" | "fsr" | "anime4k";
    /** Heights the current link-helper video offers (K2.4). */
    ytHeights?: number[];
    ytHeight?: number | null;
    onclose?: () => void;
    onSpeedChange?: (value: number) => void;
    onYtHeight?: (value: number) => void;
    onAudioTrackChange?: (id: number) => void;
    onSubtitleTrackChange?: (id: number | "no") => void;
    onAspectChange?: (value: string) => void;
    onNightModeChange?: (value: boolean) => void;
    onThemeChange?: (value: ThemeMode) => void;
    onAlwaysOnTopChange?: (value: AlwaysOnTop) => void;
    onAmbientGlowChange?: (value: "off" | "soft" | "medium" | "strong") => void;
    onUpscalePresetChange?: (value: "off" | "sharpen" | "fsr" | "anime4k") => void;
  }

  let {
    open = true,
    speed = 1,
    audioTracks = [],
    subtitleTracks = [],
    selectedAudioId = null,
    selectedSubtitleId = "no",
    aspect = "auto",
    nightMode = false,
    theme = "system",
    alwaysOnTop = "off",
    ambientGlow = "off",
    upscalePreset = "off",
    ytHeights = [],
    ytHeight = null,
    onclose = () => {},
    onSpeedChange = () => {},
    onYtHeight = () => {},
    onAudioTrackChange = () => {},
    onSubtitleTrackChange = () => {},
    onAspectChange = () => {},
    onNightModeChange = () => {},
    onThemeChange = () => {},
    onAlwaysOnTopChange = () => {},
    onAmbientGlowChange = () => {},
    onUpscalePresetChange = () => {},
  }: Props = $props();

  const aspects = ["auto", "16:9", "4:3", "1:1", "21:9"];
  const glowStrengths: { value: "off" | "soft" | "medium" | "strong"; label: string }[] = [
    { value: "off", label: "Off" },
    { value: "soft", label: "Soft" },
    { value: "medium", label: "Medium" },
    { value: "strong", label: "Strong" },
  ];
  const upscalePresets: { value: "off" | "sharpen" | "fsr" | "anime4k"; label: string; title?: string }[] = [
    { value: "off", label: "Off" },
    { value: "sharpen", label: "Sharpen" },
    { value: "fsr", label: "FSR" },
    { value: "anime4k", label: "Anime4K", title: "For cartoons. It can make HDR films darker." },
  ];  const speeds = [0.5, 0.75, 1, 1.25, 1.5, 2];
  const themes: { value: ThemeMode; label: string }[] = [
    { value: "system", label: "System" },
    { value: "dark", label: "Dark" },
    { value: "light", label: "Light" },
  ];
  const onTopModes: { value: AlwaysOnTop; label: string }[] = [
    { value: "off", label: "Off" },
    { value: "always", label: "Always" },
    { value: "playing", label: "Playing" },
  ];

  function selectValue(event: Event): string {
    return (event.currentTarget as HTMLSelectElement).value;
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      onclose();
    }
  }
</script>

{#if open}
  <div class="qs-scrim" role="presentation" onmousedown={(event) => { if (event.target === event.currentTarget) onclose(); }}>
    <div
      class="qs-drawer"
      role="dialog"
      aria-modal="true"
      aria-label="Quick settings"
      tabindex="-1"
      use:trapFocus
      onkeydown={onKeydown}
    >
      <header class="qs-header">
        <h2>Quick settings</h2>
        <button class="qs-close" aria-label="Close quick settings" onclick={onclose}>✕</button>
      </header>

      <div class="qs-body">
        <section class="qs-section" aria-labelledby="qs-speed-label">
          <h3 id="qs-speed-label">Speed</h3>
          <div class="segmented" role="group" aria-label="Playback speed">
            {#each speeds as value (value)}
              <button
                class:on={Math.abs(speed - value) < 0.005}
                aria-pressed={Math.abs(speed - value) < 0.005}
                onclick={() => onSpeedChange(value)}
              >{value}×</button>
            {/each}
          </div>
          <label class="qs-range">
            <span>Custom <b>{speed.toFixed(2)}×</b></span>
            <input
              type="range"
              min="0.25"
              max="4"
              step="0.05"
              value={speed}
              aria-label="Custom playback speed"
              oninput={(event) => onSpeedChange(Number((event.currentTarget as HTMLInputElement).value))}
            />
          </label>
        </section>

        {#if ytHeights.length > 0}
          <section class="qs-section" aria-labelledby="qs-quality-label">
            <h3 id="qs-quality-label">YouTube quality</h3>
            <div class="segmented" role="group" aria-label="YouTube quality">
              {#each ytHeights as value (value)}
                <button
                  class:on={ytHeight === value}
                  aria-pressed={ytHeight === value}
                  onclick={() => onYtHeight(value)}
                >{value}p</button>
              {/each}
            </div>
          </section>
        {/if}

        <section class="qs-section" aria-labelledby="qs-audio-label">
          <h3 id="qs-audio-label">Audio track</h3>
          <select
            class="input"
            aria-label="Audio track"
            value={selectedAudioId ?? ""}
            disabled={audioTracks.length === 0}
            onchange={(event) => onAudioTrackChange(Number(selectValue(event)))}
          >
            {#if audioTracks.length === 0}<option value="">No audio</option>{/if}
            {#each audioTracks as track (track.id)}
              <option value={track.id}>{trackLabel(track, "Track")}</option>
            {/each}
          </select>
        </section>

        <section class="qs-section" aria-labelledby="qs-sub-label">
          <h3 id="qs-sub-label">Subtitle track</h3>
          <select
            class="input"
            aria-label="Subtitle track"
            value={selectedSubtitleId ?? "no"}
            onchange={(event) => {
              const value = selectValue(event);
              onSubtitleTrackChange(value === "no" ? "no" : Number(value));
            }}
          >
            <option value="no">Off</option>
            {#each subtitleTracks as track (track.id)}
              <option value={track.id}>{trackLabel(track, "Subtitle")}</option>
            {/each}
          </select>
          <SubtitleFinder />
          <FixTiming />
        </section>

        <section class="qs-section" aria-labelledby="qs-aspect-label">
          <h3 id="qs-aspect-label">Aspect ratio</h3>
          <select class="input" aria-label="Aspect ratio" value={aspect} onchange={(event) => onAspectChange(selectValue(event))}>
            {#each aspects as value (value)}
              <option value={value}>{value === "auto" ? "Original" : value}</option>
            {/each}
          </select>
        </section>

        <section class="qs-section" aria-labelledby="qs-toggles-label">
          <h3 id="qs-toggles-label">Picture &amp; window</h3>
          <div class="qs-row">
            <span>Night mode</span>
            <button
              class="switch"
              class:on={nightMode}
              role="switch"
              aria-checked={nightMode}
              aria-label="Night mode"
              onclick={() => onNightModeChange(!nightMode)}
            ><span></span></button>
          </div>
          <div class="qs-row">
            <span>Theme</span>
            <div class="segmented" role="group" aria-label="Theme">
              {#each themes as option (option.value)}
                <button
                  class:on={theme === option.value}
                  aria-pressed={theme === option.value}
                  onclick={() => onThemeChange(option.value)}
                >{option.label}</button>
              {/each}
            </div>
          </div>
          <div class="qs-row">
            <span>Always on top</span>
            <div class="segmented" role="group" aria-label="Always on top">
              {#each onTopModes as option (option.value)}
                <button
                  class:on={alwaysOnTop === option.value}
                  aria-pressed={alwaysOnTop === option.value}
                  onclick={() => onAlwaysOnTopChange(option.value)}
                >{option.label}</button>
              {/each}
            </div>
          </div>
          <div class="qs-row">
            <span>Ambient glow</span>
            <div class="segmented" role="group" aria-label="Ambient glow">
              {#each glowStrengths as option (option.value)}
                <button
                  class:on={ambientGlow === option.value}
                  aria-pressed={ambientGlow === option.value}
                  onclick={() => onAmbientGlowChange(option.value)}
                >{option.label}</button>
              {/each}
            </div>
          </div>
          <div class="qs-row">
            <span>Upscaling</span>
            <div class="segmented" role="group" aria-label="Upscaling">
              {#each upscalePresets as option (option.value)}
                <button
                  class:on={upscalePreset === option.value}
                  aria-pressed={upscalePreset === option.value}
                  title={option.title}
                  onclick={() => onUpscalePresetChange(option.value)}
                >{option.label}</button>
              {/each}
            </div>
          </div>
        </section>
      </div>
    </div>
  </div>
{/if}

<style>
  .qs-scrim {
    position: fixed;
    inset: 0;
    z-index: 50;
    background: rgba(0, 0, 0, 0.35);
    display: flex;
    justify-content: flex-end;
  }

  .qs-drawer {
    width: min(380px, 92vw);
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--panel, #161618);
    color: var(--text, #f4f4f5);
    border-left: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    box-shadow: -20px 0 60px rgba(0, 0, 0, 0.5);
  }

  .qs-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 16px 18px;
    border-bottom: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    flex: none;
  }

  .qs-header h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 620;
  }

  .qs-close {
    border: 0;
    background: transparent;
    color: inherit;
    font-size: 15px;
    padding: 4px 8px;
    border-radius: 8px;
  }

  .qs-close:hover {
    background: var(--panel-2, #202024);
  }

  .qs-body {
    flex: 1;
    overflow-y: auto;
    padding: 8px 18px 24px;
  }

  .qs-section {
    padding: 14px 0;
    border-bottom: 1px solid var(--line, rgba(255, 255, 255, 0.14));
  }

  .qs-section:last-child {
    border-bottom: 0;
  }

  .qs-section h3 {
    margin: 0 0 10px;
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.09em;
    text-transform: uppercase;
    color: var(--muted, #a7a7b0);
  }

  .segmented {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 3px;
    padding: 3px;
    border-radius: 10px;
    background: var(--panel-2, #202024);
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
  }

  .segmented button {
    border: 0;
    background: transparent;
    color: var(--muted, #a7a7b0);
    border-radius: 7px;
    padding: 5px 9px;
    font-size: 12px;
  }

  .segmented button.on {
    background: var(--accent, #f5b45c);
    color: var(--on-accent, #111111);
    font-weight: 600;
  }

  .qs-range {
    display: grid;
    gap: 4px;
    margin-top: 10px;
    font-size: 12.5px;
    color: var(--muted, #a7a7b0);
  }

  .qs-range b {
    color: var(--text, #f4f4f5);
    font-variant-numeric: tabular-nums;
  }

  input[type="range"] {
    accent-color: var(--accent, #f5b45c);
  }

  .input {
    width: 100%;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    background: var(--panel-2, #202024);
    color: var(--text, #f4f4f5);
    border-radius: 10px;
    padding: 9px 11px;
    font-size: 13px;
  }

  .input:focus-visible {
    outline: 2px solid var(--accent, #f5b45c);
    outline-offset: 2px;
  }

  .qs-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 9px 0;
    font-size: 13px;
  }

  .switch {
    position: relative;
    width: 42px;
    height: 24px;
    border-radius: 999px;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    background: var(--panel-2, #202024);
    flex: none;
  }

  .switch span {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--muted, #a7a7b0);
    transition: transform 160ms ease;
  }

  .switch.on {
    background: var(--accent, #f5b45c);
    border-color: transparent;
  }

  .switch.on span {
    transform: translateX(18px);
    background: var(--on-accent, #111111);
  }
</style>
