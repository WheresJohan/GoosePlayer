import { beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "@testing-library/svelte";
import { DEFAULT_SETTINGS } from "../lib/types";

// P6.4: the confirm, then one clear per tile the row shows, then the home
// page's own list is read again. A row the row does not show (a film played to
// the end) is not touched.

const { clearOne, clear, clearInProgress, refreshHistory, notify, history, initial } = vi.hoisted(() => {
  const initial = [
    { id: 1, source: "c:\\proof\\clip 1.mkv", title: "Proof clip 1", kind: "file", position: 31, duration: 100, updated: 1 },
    { id: 2, source: "c:\\proof\\clip 2.mkv", title: "Proof clip 2", kind: "file", position: 32, duration: 100, updated: 2 },
  ];
  return {
    clearOne: vi.fn(),
    clear: vi.fn(),
    clearInProgress: vi.fn(),
    refreshHistory: vi.fn(),
    notify: vi.fn(),
    history: [...initial],
    initial,
  };
});

vi.mock("../lib/history", () => ({
  historyApi: {
    clear: () => clear(),
    clearOne: (source: string) => clearOne(source),
    clearInProgress: () => clearInProgress(),
    recent: vi.fn(async () => []),
    inProgress: vi.fn(async () => []),
  },
}));
vi.mock("../lib/api", () => ({
  api: new Proxy(
    {},
    {
      get: () =>
        vi.fn(async () => {
          throw new Error("the panel must not call the backend in this test");
        }),
    },
  ),
}));
vi.mock("../lib/state.svelte", () => ({
  notify: (...args: unknown[]) => notify(...args),
  openDialog: vi.fn(),
  ui: { showStats: false, dialog: null, popover: null, drawer: false },
}));
vi.mock("../lib/player.svelte", () => {
  const player = new Proxy(
    {
      settings: structuredClone(DEFAULT_SETTINGS),
      history,
      picture: { aspect: "auto", crop: "no" },
      queue: [],
      queueIndex: 0,
      audioTracks: [],
      subtitleTracks: [],
      selectedAudio: null,
      selectedSubtitle: null,
      audioDevice: "auto",
      audioDevices: [],
      hasFile: false,
      hasNext: false,
      upscalePresets: [],
      defaultScreenshotDir: "",
      refreshHistory: () => refreshHistory(),
      saveSettings: vi.fn(async () => undefined),
      resetShortcuts: vi.fn(async () => undefined),
      setSpeed: vi.fn(),
      setRepeat: vi.fn(),
      toggleStats: vi.fn(),
      openFileDialog: vi.fn(),
      loadSubtitleFile: vi.fn(),
      prevFile: vi.fn(),
      nextFile: vi.fn(),
      rotate: vi.fn(),
      adjustAudioDelay: vi.fn(),
      adjustSubtitleDelay: vi.fn(),
      setPicture: vi.fn(),
      setCrop: vi.fn(),
      setAudioTrack: vi.fn(),
      setSubtitleTrack: vi.fn(),
      setAudioOutput: vi.fn(),
      setSubtitleStyle: vi.fn(),
    },
    {
      get: (target, key) => (key in target ? target[key as keyof typeof target] : vi.fn()),
    },
  );
  return { player };
});

import SettingsPanel from "../components/SettingsPanel.svelte";
import { player } from "../lib/player.svelte";

describe("Accent row", () => {
  it("marks the chosen colour after a change of theme", () => {
    // The default accent is the dark amber; this panel draws the light theme.
    const { container, unmount } = render(SettingsPanel);
    const marked = [...container.querySelectorAll(".swatch.on")].map((swatch) => swatch.getAttribute("title"));
    expect(marked).toEqual(["Amber"]);
    unmount();
  });
});

describe("Autoplay row", () => {
  it("says that it plays the next file, not only that it counts down", () => {
    const { getByLabelText, unmount } = render(SettingsPanel);
    const row = getByLabelText("Autoplay the next file").closest(".row");
    expect(row?.textContent).toContain("Play the next file automatically");
    unmount();
  });
});

describe("Language rules", () => {
  it("name the list the engine compares the sound with", () => {
    // mpv's subs-with-matching-audio looks at slang, never at alang.
    player.settings.useLanguageRules = true;
    const { getByLabelText, unmount } = render(SettingsPanel);
    expect(getByLabelText("When the sound is in one of my subtitle languages")).toBeTruthy();
    unmount();
    player.settings.useLanguageRules = false;
  });
});

describe("Clear recent videos", () => {
  beforeEach(() => {
    clearOne.mockClear();
    clear.mockClear();
    clearInProgress.mockClear();
    refreshHistory.mockReset();
    refreshHistory.mockResolvedValue(true);
    notify.mockClear();
    history.splice(0, history.length, ...initial.map((entry) => ({ ...entry })));
  });

  it("asks first, and does nothing when the confirm is declined", async () => {
    const confirm = vi.fn(async () => false);
    vi.stubGlobal("confirm", confirm);
    const { getByText, unmount } = render(SettingsPanel);
    getByText("Clear recent videos").click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(confirm).toHaveBeenCalledWith(
      "Clear the recent videos on the home page? This cannot be undone.",
    );
    expect(clearOne).not.toHaveBeenCalled();
    expect(clearInProgress).not.toHaveBeenCalled();
    expect(clear).not.toHaveBeenCalled();
    unmount();
    vi.unstubAllGlobals();
  });

  it("does nothing while the box is still open (the plugin's Pending Promise)", async () => {
    // The full regression for the live review's blocker: the dialog plugin's
    // confirm is async, and a Promise is truthy, so a synchronous guard would
    // clear while the box is open. Nothing may be deleted until an answer.
    const confirm = vi.fn(() => new Promise<boolean>(() => undefined));
    vi.stubGlobal("confirm", confirm);
    const { getByText, unmount } = render(SettingsPanel);
    getByText("Clear recent videos").click();
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(clearOne).not.toHaveBeenCalled();
    expect(clearInProgress).not.toHaveBeenCalled();
    expect(refreshHistory).not.toHaveBeenCalled();
    unmount();
    vi.unstubAllGlobals();
  });

  it("does nothing when the answer is a boolean false and when the dialog fails", async () => {
    vi.stubGlobal("confirm", () => false);
    const declined = render(SettingsPanel);
    declined.getByText("Clear recent videos").click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(clearOne).not.toHaveBeenCalled();
    declined.unmount();

    vi.stubGlobal("confirm", () => {
      throw new Error("the dialog failed");
    });
    const failed = render(SettingsPanel);
    failed.getByText("Clear recent videos").click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(clearOne).not.toHaveBeenCalled();
    failed.unmount();
    vi.unstubAllGlobals();
  });

  it("clears every in-progress row with one backend call, then reads the list again", async () => {
    const confirm = vi.fn(async () => true);
    vi.stubGlobal("confirm", confirm);
    clearInProgress.mockImplementation(async () => {
      history.splice(0, history.length);
      return 2;
    });
    refreshHistory.mockResolvedValue(true);
    const { getByText, unmount } = render(SettingsPanel);
    getByText("Clear recent videos").click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(clearInProgress).toHaveBeenCalledTimes(1);
    expect(clearOne).not.toHaveBeenCalled();
    expect(clear).not.toHaveBeenCalled();
    expect(refreshHistory).toHaveBeenCalledTimes(1);
    expect(notify).toHaveBeenCalledWith("Recent videos cleared.", { tone: "ok", ms: 2500 });
    unmount();
    vi.unstubAllGlobals();
  });

  it("shows the storage error and announces no success when the clear fails", async () => {
    vi.stubGlobal("confirm", vi.fn(async () => true));
    clearInProgress.mockRejectedValue(new Error("disk full"));
    refreshHistory.mockResolvedValue(true);
    const { getByText, unmount } = render(SettingsPanel);
    getByText("Clear recent videos").click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(clearInProgress).toHaveBeenCalledTimes(1);
    expect(notify).toHaveBeenCalledWith(expect.stringContaining("disk full"), { tone: "warn" });
    expect(notify).not.toHaveBeenCalledWith("Recent videos cleared.", expect.anything());
    expect(refreshHistory).toHaveBeenCalledTimes(1);
    unmount();
    vi.unstubAllGlobals();
  });

  it("does not claim success when an in-progress row still remains after the clear", async () => {
    vi.stubGlobal("confirm", vi.fn(async () => true));
    clearInProgress.mockResolvedValue(1);
    refreshHistory.mockResolvedValue(true);
    const { getByText, unmount } = render(SettingsPanel);
    getByText("Clear recent videos").click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(notify).toHaveBeenCalledWith(expect.stringContaining("could not be cleared"), { tone: "warn" });
    expect(notify).not.toHaveBeenCalledWith("Recent videos cleared.", expect.anything());
    unmount();
    vi.unstubAllGlobals();
  });
});
