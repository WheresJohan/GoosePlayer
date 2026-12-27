import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { openPopover, ui } from "../lib/state.svelte";
import { player } from "../lib/player.svelte";
import { updater } from "../lib/updater.svelte";
import LibraryView from "./LibraryView.svelte";
import SettingsPanel from "./SettingsPanel.svelte";
import SubtitleFinder from "./SubtitleFinder.svelte";
import SubtitlePopover from "./SubtitlePopover.svelte";

vi.mock("../lib/api", () => ({
  api: new Proxy({}, {
    get: (_, name) => async () => {
      if (name === "osSearch") throw "OpenSubtitles needs your API key. Add it in Settings, under OpenSubtitles.";
      if (name === "tmdbStatus") return { keySet: false };
      if (name === "libraryList") return { rows: [], total: 0 };
      return String(name).startsWith("library") ? [] : null;
    },
  }),
}));

function openTab() {
  cleanup();
  const view = render(SettingsPanel);
  return view.getAllByRole("tab").find((tab) => tab.getAttribute("aria-selected") === "true")?.textContent;
}

describe("Settings entry points", () => {
  afterEach(() => {
    cleanup();
    player.settings.useLanguageRules = false;
  });

  it("opens on Playback, also after an entry point chose another tab", () => {
    openPopover("settings", "online");
    expect(openTab()).toBe("Online");
    openPopover("settings");
    expect(openTab()).toBe("Playback");
  });

  it("opens Online from the library's TMDB button", async () => {
    openPopover(null);
    const view = render(LibraryView);
    await fireEvent.click(view.getByText("TMDB key…"));
    expect(ui.popover).toBe("settings");
    expect(openTab()).toBe("Online");
  });

  it("opens Online from the subtitle finder when the key is missing", async () => {
    openPopover("subtitles");
    const view = render(SubtitleFinder);
    await fireEvent.click(view.getByText("Find subtitles"));
    await fireEvent.click(await view.findByText("Open Settings"));
    expect(ui.popover).toBe("settings");
    expect(openTab()).toBe("Online");
  });

  it("opens Audio & subtitles from the subtitle style button", async () => {
    openPopover("subtitles");
    const view = render(SubtitlePopover);
    await fireEvent.click(view.getByText("Style…"));
    expect(openTab()).toBe("Audio & subtitles");
  });

  it("shows the language controls only while the rules are on", async () => {
    const view = render(SettingsPanel);
    expect(view.queryByLabelText("Add an audio language")).toBeNull();
    player.settings.useLanguageRules = true;
    await tick();
    const panel = view.container.querySelector("#settings-panel-subtitles")!;
    for (const name of ["Add an audio language", "Add a subtitle language", "When no subtitle in my languages exists"]) {
      expect(panel.contains(view.getByLabelText(name))).toBe(true);
    }
  });

  it("shows a waiting update in About", () => {
    updater.info = { version: "9.9.9", date: null, notes: "news", size: 0 } as unknown as typeof updater.info;
    const view = render(SettingsPanel);
    const about = view.container.querySelector("#settings-panel-about")!;
    expect(about.contains(view.getByText("Install update"))).toBe(true);
    expect(about.contains(view.getByText("Later"))).toBe(true);
    updater.info = null;
  });
});
