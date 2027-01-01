<script lang="ts">
  import { formatDelay, formatTime } from "../lib/format";
  import { player } from "../lib/player.svelte";
  import { openDialog, ui, notify } from "../lib/state.svelte";
  import { api } from "../lib/api";
  import type { YtToolsStatus } from "../lib/api";
  import { ACCENTS } from "../lib/theme";
  import { isPictureSubtitle } from "../lib/subtitles";
  import { historyApi } from "../lib/history";
  import { askOwner } from "../lib/confirm";
  import { checkForUpdates, dismissUpdate, installUpdate, updater } from "../lib/updater.svelte";
  import type { Settings } from "../lib/types";
  import Icon from "./Icon.svelte";
  import RangeRow from "./RangeRow.svelte";
  import DockThemeRow from "./DockThemeRow.svelte";
  import Switch from "./Switch.svelte";
  import OpenSubtitlesSettings from "./OpenSubtitlesSettings.svelte";
  // The About section shows these files as they are in the repo root, so the
  // texts on screen cannot drift from the files shipped with the app.
  import licenseText from "../../LICENSE?raw";
  import thirdPartyText from "../../THIRD_PARTY_NOTICES.md?raw";

  const settings = $derived(player.settings);
  const picture = $derived(player.picture);
  const style = $derived(settings.subtitleStyle);
  const customCrop = $derived(/^\d+x\d+/.test(picture.crop));
  const screenshotFolder = $derived(settings.screenshotDir || player.defaultScreenshotDir);

  let tools = $state<YtToolsStatus | null>(null);
  let linkType = $state(false);
  let toolsBusy = $state(false);
  const updateInfo = $derived(updater.info);
  const tmdbLogo = new URL("../lib/assets/tmdb-logo.svg", import.meta.url).href;
  const gooseIcon = new URL("../lib/assets/gooseplayer-icon.svg", import.meta.url).href;

  // G4.4: the TMDB key. The page sends it once and never gets it back.
  let tmdbKey = $state("");
  let tmdbSet = $state(false);
  let tmdbNote = $state("");

  $effect(() => {
    void api.tmdbStatus().then((state) => (tmdbSet = state.keySet)).catch(() => undefined);
  });

  async function saveTmdb() {
    try {
      const state = await api.tmdbSave(tmdbKey);
      tmdbSet = state.keySet;
      tmdbKey = "";
      tmdbNote = "The key is saved. Test the connection to be sure it works.";
    } catch (problem) {
      tmdbNote = String(problem);
    }
  }

  async function testTmdb() {
    try {
      const answer = await api.tmdbTest();
      tmdbNote = answer.message;
    } catch (problem) {
      tmdbNote = String(problem);
    }
  }

  async function removeTmdb() {
    try {
      const state = await api.tmdbRemove();
      tmdbSet = state.keySet;
      tmdbNote = "The key was removed.";
    } catch (problem) {
      tmdbNote = String(problem);
    }
  }

  const bookmarklet =
    "javascript:(()=>{location.href='gooseplayer://open?url='+encodeURIComponent(location.href)})()";

  $effect(() => {
    void api.ytToolsStatus().then((value) => (tools = value)).catch(() => undefined);
    void api.linkTypeStatus().then((value) => (linkType = value)).catch(() => undefined);
  });

  async function toggleLinkType() {
    try {
      linkType = await api.setLinkType(!linkType);
      notify(linkType ? "Your browser can now open links in GoosePlayer." : "The link type was removed.", {
        ms: 2600,
      });
    } catch (error) {
      notify(String(error), { tone: "warn" });
    }
  }

  async function installTools() {
    toolsBusy = true;
    try {
      if (tools?.installed) {
        const info = await api.ytUpdate();
        notify(info.message, { tone: "ok", ms: 6000 });
        tools = await api.ytToolsStatus();
      } else {
        tools = await api.ytInstall();
        notify("The link helper is ready.", { tone: "ok" });
      }
    } catch (error) {
      notify(String(error), { tone: "warn" });
    } finally {
      toolsBusy = false;
    }
  }

  const fonts = ["Segoe UI", "Arial", "Calibri", "Cambria", "Consolas", "Georgia", "Tahoma", "Times New Roman", "Verdana"];

  // P6.4: clearing every in-progress entry with the same predicate as the
  // home page, in one backend operation independent of its 20-row display
  // limit. The operation also removes the matching resume entries and leaves
  // finished films, the queue, downloaded subtitles and the library alone.
  let clearBusy = $state(false);
  async function clearRecentVideos() {
    // The dialog plugin's confirm is async: await it, and only an explicit yes
    // may clear anything (Cancel, dismissal or a failure leave the rows).
    if (!(await askOwner("Clear the recent videos on the home page? This cannot be undone."))) return;
    clearBusy = true;
    try {
      await historyApi.clearInProgress();
      const verified = await player.refreshHistory();
      if (!verified) {
        throw new Error("The recent videos were cleared, but the home list could not be verified.");
      }
      if (player.history.length > 0) {
        throw new Error("Some recent videos could not be cleared.");
      }
      notify("Recent videos cleared.", { tone: "ok", ms: 2500 });
    } catch (problem) {
      notify(String(problem), { tone: "warn" });
      // A failed call still refreshes the row so it shows the true state.
      await player.refreshHistory().catch(() => undefined);
    } finally {
      clearBusy = false;
    }
  }

  /// F5.1: the fixed list the owner picks from. mpv takes ISO 639-1 or -2.
  const LANGUAGES: { code: string; name: string }[] = [
    { code: "en", name: "English (en)" },
    { code: "eng", name: "English (eng)" },
    { code: "ja", name: "Japanese (ja)" },
    { code: "jpn", name: "Japanese (jpn)" },
    { code: "es", name: "Spanish (es)" },
    { code: "spa", name: "Spanish (spa)" },
    { code: "fr", name: "French (fr)" },
    { code: "fre", name: "French (fre)" },
    { code: "de", name: "German (de)" },
    { code: "ger", name: "German (ger)" },
    { code: "it", name: "Italian (it)" },
    { code: "ita", name: "Italian (ita)" },
    { code: "pt", name: "Portuguese (pt)" },
    { code: "por", name: "Portuguese (por)" },
    { code: "ru", name: "Russian (ru)" },
    { code: "rus", name: "Russian (rus)" },
    { code: "zh", name: "Chinese (zh)" },
    { code: "chi", name: "Chinese (chi)" },
    { code: "ko", name: "Korean (ko)" },
    { code: "kor", name: "Korean (kor)" },
    { code: "ar", name: "Arabic (ar)" },
    { code: "ara", name: "Arabic (ara)" },
    { code: "nl", name: "Dutch (nl)" },
    { code: "dut", name: "Dutch (dut)" },
    { code: "pl", name: "Polish (pl)" },
    { code: "pol", name: "Polish (pol)" },
    { code: "sv", name: "Swedish (sv)" },
    { code: "swe", name: "Swedish (swe)" },
    { code: "da", name: "Danish (da)" },
    { code: "dan", name: "Danish (dan)" },
    { code: "no", name: "Norwegian (no)" },
    { code: "nor", name: "Norwegian (nor)" },
    { code: "fi", name: "Finnish (fi)" },
    { code: "fin", name: "Finnish (fin)" },
    { code: "tr", name: "Turkish (tr)" },
    { code: "tur", name: "Turkish (tur)" },
    { code: "hi", name: "Hindi (hi)" },
    { code: "hin", name: "Hindi (hin)" },
  ];

  function languageName(code: string): string {
    return LANGUAGES.find((entry) => entry.code === code)?.name ?? code;
  }

  type LanguageKey = "audioLanguages" | "subtitleLanguages";

  function addLanguage(key: LanguageKey, code: string) {
    if (!code) return;
    const list = settings[key];
    if (list.includes(code) || list.length >= 8) return;
    player.patchSettings({ [key]: [...list, code] } as Partial<Settings>);
  }

  function removeLanguage(key: LanguageKey, code: string) {
    player.patchSettings({ [key]: settings[key].filter((entry) => entry !== code) } as Partial<Settings>);
  }

  function moveLanguage(key: LanguageKey, index: number, step: number) {
    const list = [...settings[key]];
    const target = index + step;
    if (target < 0 || target >= list.length) return;
    [list[index], list[target]] = [list[target], list[index]];
    player.patchSettings({ [key]: list } as Partial<Settings>);
  }

  function selectValue(event: Event): string {
    return (event.currentTarget as HTMLSelectElement).value;
  }
  function inputValue(event: Event): string {
    return (event.currentTarget as HTMLInputElement).value;
  }

  const TABS = [
    { id: "playback", icon: "play", label: "Playback" },
    { id: "picture", icon: "camera", label: "Picture" },
    { id: "subtitles", icon: "subtitles", label: "Audio & subtitles" },
    { id: "interface", icon: "settings", label: "Interface" },
    { id: "online", icon: "link", label: "Online" },
    { id: "about", icon: "info", label: "About" },
  ];
  let activeTab = $state((TABS.find((tab) => tab.id === ui.settingsSection) ?? TABS[0]).id);

  function onTabKey(event: KeyboardEvent, index: number) {
    if (event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
    const last = TABS.length - 1;
    const target = {
      ArrowUp: index === 0 ? last : index - 1,
      ArrowDown: index === last ? 0 : index + 1,
      ArrowLeft: index === 0 ? last : index - 1,
      ArrowRight: index === last ? 0 : index + 1,
      Home: 0,
      End: last,
    }[event.key];
    if (target === undefined) return;
    event.preventDefault();
    // The arrows also seek the film; on a tab they only move between tabs.
    event.stopPropagation();
    activeTab = TABS[target].id;
    document.getElementById(`settings-tab-${activeTab}`)?.focus();
  }
</script>

<div class="tabs" role="tablist" aria-orientation="vertical" aria-label="Settings categories">
  {#each TABS as tab, index (tab.id)}
    <button
      class="tab"
      role="tab"
      id={`settings-tab-${tab.id}`}
      aria-controls={`settings-panel-${tab.id}`}
      aria-selected={activeTab === tab.id}
      tabindex={activeTab === tab.id ? 0 : -1}
      onclick={() => (activeTab = tab.id)}
      onkeydown={(event) => onTabKey(event, index)}
    ><Icon name={tab.icon} size={16} />{tab.label}</button>
  {/each}
</div>

<!-- Every panel stays mounted, so a key typed but not yet saved survives a change of tab. -->
<div class="popover-body tab-panel" class:active={activeTab === "playback"} role="tabpanel" id="settings-panel-playback" aria-labelledby="settings-tab-playback" tabindex="-1">
<section class="section">
  <h3>Files</h3>
  <div class="button-row">
    <button class="btn" onclick={() => void player.openFileDialog()}><Icon name="folder" size={15} /> Open file</button>
    <button class="btn" onclick={() => openDialog("openUrl")}><Icon name="link" size={15} /> Open link</button>
  </div>
  <div class="button-row" style="margin-top:7px">
    <button class="btn small" onclick={() => void player.prevFile()} disabled={!player.hasFile}>Previous file</button>
    <button class="btn small" onclick={() => void player.nextFile()} disabled={!player.hasNext}>Next file</button>
    {#if player.queue.length > 0}
      <span class="row-value" style="align-self:center">{player.queueIndex + 1} of {player.queue.length}</span>
    {/if}
  </div>
</section>

<section class="section">
  <h3>Playback</h3>
  <RangeRow
    label="Speed"
    value={settings.speed}
    min={0.25}
    max={4}
    step={0.05}
    display={`${settings.speed.toFixed(2)}×`}
    onchange={(value) => void player.setSpeed(value)}
  />
  <div class="button-row">
    {#each [0.5, 1, 1.25, 1.5, 2] as speed}
      <button class="btn small" class:active={Math.abs(settings.speed - speed) < 0.01} onclick={() => void player.setSpeed(speed)}>{speed}×</button>
    {/each}
  </div>

  <div class="row">
    <span class="row-label">Repeat</span>
    <div class="row-control">
      <div class="segmented">
        <button class:on={settings.repeat === "off"} onclick={() => void player.setRepeat("off")}>Off</button>
        <button class:on={settings.repeat === "one"} onclick={() => void player.setRepeat("one")}>One</button>
        <button class:on={settings.repeat === "all"} onclick={() => void player.setRepeat("all")}>Folder</button>
      </div>
    </div>
  </div>

  <div class="row">
    <span class="row-label">A–B loop</span>
    <div class="row-control">
      <button class="btn small" onclick={() => void player.setABStart()}>Set A</button>
      <button class="btn small" onclick={() => void player.setABEnd()}>Set B</button>
      <button class="btn small ghost" onclick={() => void player.clearAB()}>Clear</button>
    </div>
  </div>
  <p class="footnote">
    A {player.abA === null ? "—" : formatTime(player.abA)} · B {player.abB === null ? "—" : formatTime(player.abB)}
  </p>

  <div class="row">
    <span class="row-label">Resume where I stopped</span>
    <Switch checked={settings.resumeEnabled} label="Resume playback" onchange={(value) => player.setResumeEnabled(value)} />
  </div>
  <div class="row">
    <span class="row-label">Play the next file automatically</span>
    <Switch checked={settings.autoplayNext} label="Autoplay the next file" onchange={(value) => player.setAutoplayNext(value)} />
  </div>
  <div class="row">
    <span class="row-label">
      Invert timeline wheel
      <span class="direction">{settings.invertTimelineWheel ? "Up seeks backward, down seeks forward" : "Up seeks forward, down seeks backward"}</span>
    </span>
    <Switch checked={settings.invertTimelineWheel} label="Invert timeline wheel" onchange={(value) => player.patchSettings({ invertTimelineWheel: value })} />
  </div>
  <div class="row">
    <span class="row-label">Skip the intro chapter</span>
    <Switch checked={settings.skipIntro} label="Skip the intro chapter" onchange={(value) => player.patchSettings({ skipIntro: value })} />
  </div>
  <div class="row">
    <span class="row-label">Skip the recap chapter</span>
    <Switch checked={settings.skipRecap} label="Skip the recap chapter" onchange={(value) => player.patchSettings({ skipRecap: value })} />
  </div>
  <div class="row">
    <span class="row-label">Skip the credits chapter</span>
    <Switch checked={settings.skipCredits} label="Skip the credits chapter" onchange={(value) => player.patchSettings({ skipCredits: value })} />
  </div>

  <div class="row wide">
    <span class="row-label">Chapters</span>
    {#if player.chapters.length}
      <div class="list">
        {#each player.chapters as chapter, index (chapter.time)}
          <button class:on={player.chapter === index} onclick={() => void player.seekToChapter(index)}>
            <span>{chapter.title}</span>
            <span class="muted">{formatTime(chapter.time)}</span>
          </button>
        {/each}
      </div>
    {:else}
      <span class="empty-note">No chapters in this file.</span>
    {/if}
  </div>
</section>

<section class="section">
  <h3>Recent videos</h3>
  <div class="button-row">
    <button class="btn small danger" onclick={() => void clearRecentVideos()} disabled={clearBusy}>
      Clear recent videos
    </button>
  </div>
  <p class="footnote">Empties the list on the home page and the watch progress those tiles carry. A film played to the end is not on that list and stays in the history panel; the play queue, downloaded subtitles and library stay as they are.</p>
</section>
</div>

<div class="popover-body tab-panel" class:active={activeTab === "picture"} role="tabpanel" id="settings-panel-picture" aria-labelledby="settings-tab-picture" tabindex="-1">
<section class="section">
  <h3>Picture</h3>
  <RangeRow label="Brightness" value={picture.brightness} min={-100} max={100} onchange={(value) => void player.setPicture({ brightness: value })} />
  <RangeRow label="Contrast" value={picture.contrast} min={-100} max={100} onchange={(value) => void player.setPicture({ contrast: value })} />
  <RangeRow label="Saturation" value={picture.saturation} min={-100} max={100} onchange={(value) => void player.setPicture({ saturation: value })} />
  <RangeRow label="Gamma" value={picture.gamma} min={-100} max={100} onchange={(value) => void player.setPicture({ gamma: value })} />

  <div class="field-grid" style="margin-top:6px">
    <label>
      Aspect ratio
      <select class="input" value={picture.aspect} onchange={(event) => void player.setPicture({ aspect: selectValue(event) })}>
        <option value="auto">Original</option>
        <option value="16:9">16:9</option>
        <option value="4:3">4:3</option>
        <option value="1:1">1:1</option>
        <option value="21:9">21:9</option>
      </select>
    </label>
    <label>
      Crop
      <select class="input" value={customCrop ? "custom" : picture.crop} onchange={(event) => { const value = selectValue(event); if (value !== "custom") void player.setCrop(value); }}>
        <option value="none">None</option>
        <option value="16:9">16:9</option>
        <option value="4:3">4:3</option>
        <option value="1:1">1:1</option>
        <option value="21:9">21:9</option>
        {#if customCrop}<option value="custom">Detected black bars</option>{/if}
      </select>
    </label>
  </div>

  <div class="button-row" style="margin-top:8px">
    <button class="btn small" onclick={() => void player.rotate()}><Icon name="rotate" size={15} /> Rotate {picture.rotate}°</button>
    <button class="btn small" class:active={picture.flipH} onclick={() => void player.flip("h")}>Flip H</button>
    <button class="btn small" class:active={picture.flipV} onclick={() => void player.flip("v")}>Flip V</button>
    <button class="btn small" class:active={picture.deinterlace} onclick={() => void player.toggleDeinterlace()}>Deinterlace</button>
  </div>
  <div class="button-row" style="margin-top:7px">
    <button class="btn small" onclick={() => void player.startAutoCrop()} disabled={picture.autoCrop}>
      {picture.autoCrop ? "Looking for bars…" : "Remove black bars"}
    </button>
    <button class="btn small ghost" onclick={() => void player.resetPicture()}><Icon name="reset" size={14} /> Reset picture</button>
  </div>

  <div class="row">
    <span class="row-label">Upscaling</span>
    <div class="row-control">
      <div class="segmented" role="group" aria-label="Upscaling">
        <button class:on={settings.upscalePreset === "off"} aria-pressed={settings.upscalePreset === "off"} onclick={() => void player.setUpscalePreset("off")}>Off</button>
        <button class:on={settings.upscalePreset === "sharpen"} aria-pressed={settings.upscalePreset === "sharpen"} onclick={() => void player.setUpscalePreset("sharpen")}>Sharpen</button>
        <button class:on={settings.upscalePreset === "fsr"} aria-pressed={settings.upscalePreset === "fsr"} onclick={() => void player.setUpscalePreset("fsr")}>FSR</button>
        <button class:on={settings.upscalePreset === "anime4k"} aria-pressed={settings.upscalePreset === "anime4k"} title="For cartoons. It can make HDR films darker." onclick={() => void player.setUpscalePreset("anime4k")}>Anime4K</button>
      </div>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Ambient glow</span>
    <div class="row-control">
      <div class="segmented" role="group" aria-label="Ambient glow">
        <button class:on={settings.ambientGlow === "off"} aria-pressed={settings.ambientGlow === "off"} onclick={() => void player.setAmbientGlow("off")}>Off</button>
        <button class:on={settings.ambientGlow === "soft"} aria-pressed={settings.ambientGlow === "soft"} onclick={() => void player.setAmbientGlow("soft")}>Soft</button>
        <button class:on={settings.ambientGlow === "medium"} aria-pressed={settings.ambientGlow === "medium"} onclick={() => void player.setAmbientGlow("medium")}>Medium</button>
        <button class:on={settings.ambientGlow === "strong"} aria-pressed={settings.ambientGlow === "strong"} onclick={() => void player.setAmbientGlow("strong")}>Strong</button>
      </div>
    </div>
  </div>
</section>

<section class="section">
  <h3>Screenshots</h3>
  <div class="row wide">
    <span class="row-label">Folder</span>
    <div class="row-control">
      <input class="input" type="text" readonly value={screenshotFolder} />
      <button class="btn small" onclick={() => void player.chooseScreenshotFolder()}>Choose</button>
      <button class="btn small" onclick={() => void player.revealFolder(screenshotFolder)} aria-label="Open the screenshot folder">Open</button>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Include subtitles in the picture</span>
    <Switch checked={settings.screenshotIncludeSubs} label="Include subtitles" onchange={(value) => player.setScreenshotIncludeSubs(value)} />
  </div>
  <div class="button-row">
    <button class="btn small" onclick={() => void player.takeScreenshot("file")}>
      <Icon name="camera" size={15} /> Save
    </button>
    <button class="btn small" onclick={() => void player.takeScreenshot("clipboard")}>
      <Icon name="copy" size={15} /> Copy
    </button>
  </div>
  <p class="footnote">Ctrl+S saves to the folder; Ctrl+Shift+S copies to the clipboard.</p>
</section>

<section class="section">
  <h3>Media info</h3>
  <div class="button-row">
    <button class="btn small" onclick={() => player.toggleStats()}>
      <Icon name="info" size={15} /> {ui.showStats ? "Hide live stats" : "Show live stats"}
    </button>
  </div>
  <p class="footnote">Codec, resolution, bitrate, HDR, hardware decoding and dropped frames, live.</p>
</section>
</div>

<div class="popover-body tab-panel" class:active={activeTab === "subtitles"} role="tabpanel" id="settings-panel-subtitles" aria-labelledby="settings-tab-subtitles" tabindex="-1">
<section class="section">
  <h3>Audio</h3>
  <div class="row">
    <span class="row-label">Track</span>
    <div class="row-control">
      <select class="input" value={player.selectedAudio?.id ?? ""} onchange={(event) => void player.setAudioTrack(Number(selectValue(event)))} disabled={!player.audioTracks.length}>
        {#if !player.audioTracks.length}<option value="">No audio</option>{/if}
        {#each player.audioTracks as track (track.id)}
          <option value={track.id}>{track.title || track.lang || `Track ${track.id}`}{track.codec ? ` · ${track.codec}` : ""}</option>
        {/each}
      </select>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Delay</span>
    <div class="row-control">
      <button class="btn small" onclick={() => void player.adjustAudioDelay(-0.05)}>−50 ms</button>
      <span class="row-value">{formatDelay(player.audioDelay, 50)}</span>
      <button class="btn small" onclick={() => void player.adjustAudioDelay(0.05)}>+50 ms</button>
      <button class="btn small ghost" onclick={() => void player.setAudioDelay(0)}>Reset</button>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Output device</span>
    <div class="row-control">
      <select class="input" value={player.audioDevice} onchange={(event) => void player.setAudioOutput(selectValue(event))}>
        <option value="">Automatic</option>
        {#each player.audioDevices as device (device.name)}
          <option value={device.name}>{device.description}</option>
        {/each}
      </select>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Night mode (even out loud and quiet parts)</span>
    <Switch checked={player.nightMode} label="Night mode" onchange={() => void player.toggleNightMode()} />
  </div>
</section>

<section class="section" id="settings-subtitles">
  <h3>Subtitles</h3>
  <div class="row">
    <span class="row-label">Track</span>
    <div class="row-control">
      <select class="input" value={player.selectedSubtitle?.id ?? "no"} onchange={(event) => { const value = selectValue(event); void player.setSubtitleTrack(value === "no" ? "no" : Number(value)); }}>
        <option value="no">Off</option>
        {#each player.subtitleTracks as track (track.id)}
          <option value={track.id}>{track.title || track.lang || `Subtitle ${track.id}`}{track.external ? " (external)" : ""}</option>
        {/each}
      </select>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Delay</span>
    <div class="row-control">
      <button class="btn small" onclick={() => void player.adjustSubtitleDelay(-0.1)}>−100 ms</button>
      <span class="row-value">{formatDelay(player.subDelay, 100)}</span>
      <button class="btn small" onclick={() => void player.adjustSubtitleDelay(0.1)}>+100 ms</button>
      <button class="btn small ghost" onclick={() => void player.setSubtitleDelay(0)}>Reset</button>
    </div>
  </div>
  {#if player.subtitleTracks.some((track) => isPictureSubtitle(track))}
    <div class="button-row" style="margin-top:8px">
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
        <button class="btn small ghost" onclick={() => void player.cancelPictureConversion()}>Cancel</button>
      {/if}
    </div>
    {#if player.pictureSubs.running}
      <progress max="1" value={player.pictureSubs.progress} style="width:100%"></progress>
    {/if}
    {#if player.pictureSubs.message}
      <p class="hint" role="status">{player.pictureSubs.message}</p>
    {/if}
  {/if}
  <div class="button-row" style="margin-top:7px">
    <button class="btn small" onclick={() => void player.loadSubtitleFile()}>Load subtitle file…</button>
  </div>
  <div class="field-grid" style="margin-top:10px">
    <label>
      Font
      <select class="input" value={style.fontFamily} onchange={(event) => void player.setSubtitleStyle({ fontFamily: selectValue(event) })}>
        {#each fonts as font}<option value={font}>{font}</option>{/each}
      </select>
    </label>
    <label>
      Size
      <input type="number" class="input" min="20" max="100" value={style.fontSize} onchange={(event) => void player.setSubtitleStyle({ fontSize: Number(inputValue(event)) })} />
    </label>
    <label>
      Colour
      <input type="color" value={style.color} oninput={(event) => void player.setSubtitleStyle({ color: inputValue(event) })} />
    </label>
    <label>
      Outline colour
      <input type="color" value={style.borderColor} oninput={(event) => void player.setSubtitleStyle({ borderColor: inputValue(event) })} />
    </label>
  </div>
  <RangeRow label="Outline" value={style.borderSize} min={0} max={8} step={0.5} onchange={(value) => void player.setSubtitleStyle({ borderSize: value })} />
  <RangeRow label="Shadow" value={style.shadowOffset} min={0} max={8} step={0.5} onchange={(value) => void player.setSubtitleStyle({ shadowOffset: value })} />
  <RangeRow label="Height" value={style.position} min={0} max={150} onchange={(value) => void player.setSubtitleStyle({ position: value })} />
  <div class="row">
    <span class="row-label">Keep the ASS author's styling</span>
    <Switch checked={!style.assOverride} label="Keep ASS styling" onchange={(value) => void player.setSubtitleStyle({ assOverride: !value })} />
  </div>
  <div class="row">
    <span class="row-label">Bold</span>
    <Switch checked={style.bold} label="Bold subtitles" onchange={(value) => void player.setSubtitleStyle({ bold: value })} />
  </div>
  <button class="btn small ghost" onclick={() => void player.setSubtitleStyle({ fontFamily: "Segoe UI", fontSize: 52, color: "#FFFFFF", borderColor: "#000000", borderSize: 2.5, shadowOffset: 0.5, position: 95, assOverride: false, bold: false })}>
    Reset subtitle style
  </button>
</section>

<section class="section">
  <h3>Languages</h3>
  <div class="row">
    <span class="row-label">Use language rules</span>
    <Switch
      checked={settings.useLanguageRules}
      label="Use language rules"
      onchange={(value) => player.patchSettings({ useLanguageRules: value })}
    />
  </div>
  {#if settings.useLanguageRules}
    <p class="hint">
      The player picks the tracks: a language in your list first, then the rules below. A
      track you pick by hand stays for that file. These act on the next file.
    </p>
    <div class="row wide">
      <span class="row-label">My audio languages</span>
      <div class="row-control column">
        <div class="chips">
          {#each settings.audioLanguages as code, index (code)}
            <span class="chip">
              {languageName(code)}
              <button class="chip-btn" aria-label={`Move ${languageName(code)} earlier`} disabled={index === 0} onclick={() => moveLanguage("audioLanguages", index, -1)}>↑</button>
              <button class="chip-btn" aria-label={`Move ${languageName(code)} later`} disabled={index === settings.audioLanguages.length - 1} onclick={() => moveLanguage("audioLanguages", index, 1)}>↓</button>
              <button class="chip-btn" aria-label={`Remove ${languageName(code)}`} onclick={() => removeLanguage("audioLanguages", code)}>×</button>
            </span>
          {/each}
        </div>
        <select class="input" value="" aria-label="Add an audio language" onchange={(event) => addLanguage("audioLanguages", selectValue(event))}>
          <option value="">Add a language…</option>
          {#each LANGUAGES as lang (lang.code)}
            <option value={lang.code}>{lang.name}</option>
          {/each}
        </select>
      </div>
    </div>
    <div class="row wide">
      <span class="row-label">My subtitle languages</span>
      <div class="row-control column">
        <div class="chips">
          {#each settings.subtitleLanguages as code, index (code)}
            <span class="chip">
              {languageName(code)}
              <button class="chip-btn" aria-label={`Move ${languageName(code)} earlier`} disabled={index === 0} onclick={() => moveLanguage("subtitleLanguages", index, -1)}>↑</button>
              <button class="chip-btn" aria-label={`Move ${languageName(code)} later`} disabled={index === settings.subtitleLanguages.length - 1} onclick={() => moveLanguage("subtitleLanguages", index, 1)}>↓</button>
              <button class="chip-btn" aria-label={`Remove ${languageName(code)}`} onclick={() => removeLanguage("subtitleLanguages", code)}>×</button>
            </span>
          {/each}
        </div>
        <select class="input" value="" aria-label="Add a subtitle language" onchange={(event) => addLanguage("subtitleLanguages", selectValue(event))}>
          <option value="">Add a language…</option>
          {#each LANGUAGES as lang (lang.code)}
            <option value={lang.code}>{lang.name}</option>
          {/each}
        </select>
      </div>
    </div>
    <div class="row">
      <span class="row-label">When the sound is in one of my subtitle languages</span>
      <div class="row-control">
        <select class="input" aria-label="When the sound is in one of my subtitle languages" value={settings.subsWithMatchingAudio} onchange={(event) => player.patchSettings({ subsWithMatchingAudio: selectValue(event) as Settings["subsWithMatchingAudio"] })}>
          <option value="none">No subtitles</option>
          <option value="forced">Only forced subtitles</option>
          <option value="any">Subtitles anyway</option>
        </select>
      </div>
    </div>
    <div class="row">
      <span class="row-label">When no subtitle in my languages exists</span>
      <div class="row-control">
        <select class="input" aria-label="When no subtitle in my languages exists" value={settings.subsWhenNoMatch} onchange={(event) => player.patchSettings({ subsWhenNoMatch: selectValue(event) as Settings["subsWhenNoMatch"] })}>
          <option value="none">None</option>
          <option value="default">The file's default track</option>
        </select>
      </div>
    </div>
  {/if}
</section>
</div>

<div class="popover-body tab-panel" class:active={activeTab === "interface"} role="tabpanel" id="settings-panel-interface" aria-labelledby="settings-tab-interface" tabindex="-1">
<section class="section">
  <h3>Appearance</h3>
  <div class="row">
    <span class="row-label">Theme</span>
    <div class="row-control">
      <div class="segmented">
        <button class:on={settings.theme === "system"} onclick={() => void player.setTheme("system")}>System</button>
        <button class:on={settings.theme === "dark"} onclick={() => void player.setTheme("dark")}>Dark</button>
        <button class:on={settings.theme === "light"} onclick={() => void player.setTheme("light")}>Light</button>
      </div>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Accent</span>
    <div class="swatches">
      {#each ACCENTS as accent}
        {@const color = ui.theme === "dark" ? accent.dark : accent.light}
        <button
          class="swatch"
          class:on={[accent.dark, accent.light].includes(settings.accent.toLowerCase())}
          style:background={color}
          title={accent.name}
          aria-label={`${accent.name} accent`}
          onclick={() => void player.setAccent(color)}
        ></button>
      {/each}
    </div>
  </div>
  <div class="row">
    <span class="row-label">Thin progress line when controls hide</span>
    <Switch checked={settings.progressLine} label="Progress line" onchange={(value) => player.setProgressLine(value)} />
  </div>
</section>

<section class="section">
  <h3>Layout</h3>
  <DockThemeRow />
  <div class="row">
    <span class="row-label">Dock position</span>
    <div class="row-control">
      <div class="segmented">
        <button class:on={settings.dockPosition === "bottom"} onclick={() => player.patchSettings({ dockPosition: "bottom" })}>Bottom</button>
        <button class:on={settings.dockPosition === "top"} onclick={() => player.patchSettings({ dockPosition: "top" })}>Top</button>
      </div>
    </div>
  </div>
  <RangeRow
    label="Dock opacity"
    value={settings.dockOpacity}
    min={0.35}
    max={1}
    step={0.05}
    display={`${Math.round(settings.dockOpacity * 100)}%`}
    onchange={(value) => player.patchSettings({ dockOpacity: value })}
  />
  <RangeRow
    label="Dock size"
    value={settings.dockSize}
    min={0.8}
    max={1.4}
    step={0.05}
    display={`${Math.round(settings.dockSize * 100)}%`}
    onchange={(value) => player.patchSettings({ dockSize: value })}
  />
  <RangeRow
    label="Timeline thumbnail width"
    value={settings.thumbnailSize}
    min={64}
    max={320}
    step={8}
    display={`${Math.round(settings.thumbnailSize)} px`}
    onchange={(value) => player.patchSettings({ thumbnailSize: value })}
  />
</section>

<section class="section">
  <h3>Window</h3>
  <div class="row">
    <span class="row-label">Always on top</span>
    <div class="row-control">
      <div class="segmented">
        <button class:on={settings.alwaysOnTop === "off"} onclick={() => void player.setAlwaysOnTopMode("off")}>Off</button>
        <button class:on={settings.alwaysOnTop === "always"} onclick={() => void player.setAlwaysOnTopMode("always")}>Always</button>
        <button class:on={settings.alwaysOnTop === "playing"} onclick={() => void player.setAlwaysOnTopMode("playing")}>Playing</button>
      </div>
    </div>
  </div>
  <div class="row">
    <span class="row-label">Borderless window</span>
    <Switch checked={settings.borderless} label="Borderless window" onchange={() => void player.toggleBorderless()} />
  </div>
  <div class="row">
    <span class="row-label">Open another file in a new window</span>
    <Switch
      checked={settings.openInNewWindow}
      label="Open another file in a new window"
      onchange={(value) => player.patchSettings({ openInNewWindow: value })}
    />
  </div>
  <div class="row">
    <span class="row-label">After playback finishes</span>
    <div class="row-control">
      <select
        class="input"
        value={settings.afterPlayback}
        onchange={(event) => player.patchSettings({ afterPlayback: selectValue(event) as Settings["afterPlayback"] })}
      >
        <option value="nothing">Do nothing</option>
        <option value="pause">Pause</option>
        <option value="close">Close the player</option>
        <option value="shutdown">Shut down the PC (ask first)</option>
      </select>
    </div>
  </div>
  <div class="button-row">
    <button class="btn small" onclick={() => void player.fitWindow()}>Fit to video</button>
    <button class="btn small" onclick={() => void player.resizeWindow(50)}>50%</button>
    <button class="btn small" onclick={() => void player.resizeWindow(100)}>100%</button>
    <button class="btn small" onclick={() => void player.resizeWindow(200)}>200%</button>
  </div>
  <p class="footnote">Window size, position and screen are saved and restored on the next start.</p>
</section>

<section class="section">
  <h3>Keyboard</h3>
  <div class="button-row">
    <button class="btn small" onclick={() => openDialog("shortcuts")}>
      <Icon name="keyboard" size={15} /> All shortcuts
    </button>
    <button class="btn small ghost" onclick={() => void player.resetShortcuts()}>Reset to defaults</button>
  </div>
  <p class="footnote">Open the cheat sheet to change any key; conflicts are refused with a warning.</p>
</section>
</div>

<div class="popover-body tab-panel" class:active={activeTab === "online"} role="tabpanel" id="settings-panel-online" aria-labelledby="settings-tab-online" tabindex="-1">
<section class="section">
  <h3>Links and YouTube</h3>
  <div class="row">
    <span class="row-label">Let my browser open links in GoosePlayer</span>
    <Switch
      checked={linkType}
      label="Let my browser open links in GoosePlayer"
      onchange={() => void toggleLinkType()}
    />
  </div>
  <p class="footnote">
    Drag this link to your bookmarks bar:
    <a class="bookmark" href={bookmarklet} draggable="true">Open in GoosePlayer</a>
  </p>
  <div class="row">
    <span class="row-label">Link helper</span>
    <span class="row-value">
      {tools?.installed ? `yt-dlp ${tools.ytdlpVersion}, Deno ${tools.denoVersion}` : "Not downloaded"}
    </span>
  </div>
  <div class="button-row">
    <button class="btn small" disabled={toolsBusy} onclick={() => void installTools()}>
      {toolsBusy ? "Working…" : tools?.installed ? "Update the link helper" : "Download the link helper"}
    </button>
  </div>
  {#if tools}<p class="footnote">{tools.message} Folder: {tools.folder}</p>{/if}
</section>

<section class="section">
  <h3>OpenSubtitles</h3>
  <OpenSubtitlesSettings />
</section>

<section class="section" id="settings-tmdb">
  <h3>TMDB</h3>
  <p class="hint">
    The library uses TMDB for titles, years and posters. Paste your <strong>API Read Access Token</strong>
    (TMDB Account Settings → API → "API Read Access Token"); it is kept in Windows' Credential Manager
    and never shown again.
  </p>
  <div class="row-control column" style="margin-top:10px">
    <input
      class="input"
      type="password"
      bind:value={tmdbKey}
      placeholder={tmdbSet ? "A token is set" : "TMDB API Read Access Token"}
      aria-label="TMDB API Read Access Token"
      autocomplete="off"
    />
    <div class="button-row">
      <button class="btn small" onclick={() => void saveTmdb()} disabled={!tmdbKey.trim()}>Save</button>
      <button class="btn small ghost" onclick={() => void testTmdb()}>Test connection</button>
      <button class="btn small ghost" onclick={() => void removeTmdb()} disabled={!tmdbSet}>Remove</button>
    </div>
    <p class="hint">{tmdbNote}</p>
  </div>
</section>
</div>

<div class="popover-body tab-panel" class:active={activeTab === "about"} role="tabpanel" id="settings-panel-about" aria-labelledby="settings-tab-about" tabindex="-1">
<section class="section" id="settings-about">
  <h3>About</h3>
  <div class="about-brand">
    <img class="about-icon" src={gooseIcon} alt="GoosePlayer icon" />
    <p class="about-line">GoosePlayer <span class="about-version">{player.appVersion}</span></p>
  </div>
  <div class="button-row">
    <button class="btn small" onclick={() => void checkForUpdates()} disabled={!!updater.phase}>
      {updater.phase === "checking" ? "Checking…" : "Check for updates"}
    </button>
  </div>
  <p class="hint" role="status">{updater.note}</p>
  <div class="row">
    <span class="row-label">Check for updates at start</span>
    <Switch
      label="Check for updates at start"
      checked={player.settings.checkUpdatesAtStart}
      onchange={(on) => void player.saveSettings({ checkUpdatesAtStart: on })}
    />
  </div>
  {#if updateInfo}
    <div class="update-block">
      <p class="update-title">Version {updateInfo.version} is ready</p>
      <p class="hint">
        {updateInfo.date ? `From ${updateInfo.date}. ` : ""}{updateInfo.size
          ? `${(updateInfo.size / (1024 * 1024)).toFixed(1)} MB. `
          : ""}The update is signed; the installer runs passively.
      </p>
      {#if updateInfo.notes}
        <pre class="update-notes">{updateInfo.notes}</pre>
      {/if}
      <div class="button-row">
        <button class="btn small" onclick={() => void installUpdate()} disabled={!!updater.phase}>
          {updater.phase === "downloading" ? "Downloading…" : "Install update"}
        </button>
        <button class="btn small ghost" onclick={() => { if (!updater.phase) dismissUpdate(); }} disabled={!!updater.phase}>Later</button>
      </div>
    </div>
  {/if}
  <div class="tmdb-credit">
    <img class="tmdb-logo" src={tmdbLogo} alt="TMDB" />
    <p>This program uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.</p>
  </div>
  <details class="legal-block">
    <summary>License</summary>
    <p class="hint">GoosePlayer is released under the MIT License.</p>
    <pre class="legal-text">{licenseText.trim()}</pre>
  </details>
  <details class="legal-block">
    <summary>Third-party notices</summary>
    <p class="hint">
      The components GoosePlayer carries, with their licences and origins. The same text is in
      THIRD_PARTY_NOTICES.md, in the folder of the app, next to the licence texts in the licenses folder.
    </p>
    <pre class="legal-text">{thirdPartyText.trim()}</pre>
  </details>
</section>
</div>

<style>
  /* The tabs stay in view and only the open panel scrolls. The fixed height
     keeps the tabs in place when a short panel follows a long one. */
  :global(.popover.settings > header h2) {
    font-size: 19px;
  }
  :global(.popover.settings > .popover-body) {
    flex: 1;
    min-height: 0;
    display: flex;
    padding: 0;
    overflow: hidden;
  }
  .tabs {
    display: flex;
    flex-direction: column;
    flex: 0 0 182px;
    gap: 4px;
    padding: 14px 10px;
    border-right: 1px solid var(--line);
    overflow-y: auto;
  }
  .tab {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 12px 10px;
    border: 1px solid transparent;
    border-radius: 10px;
    background: transparent;
    color: var(--muted);
    font-size: 13px;
    white-space: nowrap;
  }
  .tab:hover {
    background: var(--panel-2);
    color: var(--text);
  }
  .tab[aria-selected="true"] {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--text);
    font-weight: 600;
  }
  .tab:focus-visible {
    outline-offset: -2px;
  }
  .direction {
    display: block;
    margin-top: 3px;
    color: var(--muted);
    font-size: 12px;
  }
  .tab-panel :global(.section) {
    margin: 0 0 14px;
    padding: 16px;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--panel);
  }
  .tab-panel :global(.section h3) {
    color: var(--text);
    text-transform: none;
    letter-spacing: normal;
    font-size: 16px;
    margin-bottom: 14px;
  }
  .tab-panel :global(.row) { min-height: 36px; }
  @media (max-width: 710px), (max-height: 440px) {
    .tabs { flex-basis: 158px; padding: 6px; gap: 2px; }
    .tab { padding: 8px 6px; gap: 5px; }
    .tab-panel.popover-body { padding: 8px; }
    .tab-panel :global(.section) { padding: 10px; }
    :global(.popover.settings > header) { padding: 6px 14px; }
  }
  .tab-panel {
    background: var(--panel-2);
    min-width: 0;
    flex: 1;
    min-height: 0;
  }
  .tab-panel:not(.active) {
    display: none;
  }
  .hint {
    overflow-wrap: anywhere;
    margin: 6px 0 2px;
    font-size: 12px;
    line-height: 1.4;
    color: var(--muted);
  }
  .row-control.column {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
    min-width: 240px;
  }
  .about-brand {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 2px 0 8px;
  }
  .about-icon {
    width: 69px;
    height: 36px;
    flex: none;
    object-fit: contain;
    filter: var(--goose-ink);
  }
  .about-line {
    margin: 0;
    font-size: 14px;
  }
  .about-version {
    color: var(--accent);
    font-variant-numeric: tabular-nums;
  }
  .tmdb-credit {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 10px 0 4px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  .tmdb-credit p {
    margin: 0;
    font-size: 11.5px;
    line-height: 1.4;
    opacity: 0.75;
  }
  .tmdb-logo {
    height: 18px;
    width: auto;
    flex: none;
  }
  .update-block {
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 8px 10px;
    margin-top: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .update-title {
    margin: 0;
    font-weight: 600;
    font-size: 13px;
  }
  .update-notes {
    margin: 0;
    max-height: 160px;
    overflow-y: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: 11.5px;
    line-height: 1.4;
    opacity: 0.8;
    font-family: inherit;
  }
  .legal-block {
    margin-top: 10px;
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 8px 10px;
  }
  .legal-block summary {
    cursor: pointer;
    font-weight: 600;
    font-size: 13px;
  }
  .legal-text {
    margin: 6px 0 2px;
    max-height: 240px;
    overflow-y: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: 11.5px;
    line-height: 1.4;
    opacity: 0.85;
    font-family: inherit;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 3px 4px 3px 8px;
    border-radius: 999px;
    background: rgba(var(--tint), 0.08);
    font-size: 12px;
  }
  .chip-btn {
    border: 0;
    background: transparent;
    color: inherit;
    cursor: pointer;
    font-size: 12px;
    line-height: 1;
    padding: 2px 4px;
    border-radius: 999px;
  }
  .chip-btn:disabled {
    opacity: 0.35;
    cursor: default;
  }
</style>
