import { beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "@testing-library/svelte";
import { DEFAULT_SETTINGS } from "../lib/types";

// The quick-settings drawer has carried the upscaling preset and the ambient
// glow all along; the full settings panel must offer the same controls,
// bound to the same player calls. The About section must show the license
// and third-party notices themselves, not only their file names.

const { setUpscalePreset, setAmbientGlow } = vi.hoisted(() => ({
  setUpscalePreset: vi.fn(async (..._args: string[]) => undefined),
  setAmbientGlow: vi.fn(async (..._args: string[]) => undefined),
}));

vi.mock("../lib/history", () => ({
  historyApi: {
    clear: vi.fn(async () => undefined),
    clearOne: vi.fn(async () => undefined),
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
  notify: vi.fn(),
  openDialog: vi.fn(),
  ui: { showStats: false, dialog: null, popover: null, drawer: false },
}));
vi.mock("../lib/player.svelte", () => {
  const player = new Proxy(
    {
      settings: structuredClone(DEFAULT_SETTINGS),
      appVersion: "0.8.1",
      history: [],
      picture: { aspect: "auto", crop: "none", rotate: 0, flipH: false, flipV: false, deinterlace: false, autoCrop: false, brightness: 0, contrast: 0, saturation: 0, gamma: 0 },
      queue: [],
      queueIndex: 0,
      chapters: [],
      chapter: 0,
      abA: null,
      abB: null,
      audioTracks: [],
      subtitleTracks: [],
      selectedAudio: null,
      selectedSubtitle: null,
      audioDevice: "",
      audioDevices: [],
      audioDelay: 0,
      subDelay: 0,
      nightMode: false,
      hasFile: false,
      hasNext: false,
      defaultScreenshotDir: "",
      pictureSubs: { running: false, progress: 0, message: "" },
      setUpscalePreset: (preset: string) => setUpscalePreset(preset),
      setAmbientGlow: (value: string) => setAmbientGlow(value),
    },
    {
      get: (target, key) => (key in target ? target[key as keyof typeof target] : vi.fn()),
    },
  );
  return { player };
});

import SettingsPanel from "../components/SettingsPanel.svelte";
import { player } from "../lib/player.svelte";

describe("Picture section carries the quick settings", () => {
  beforeEach(() => {
    setUpscalePreset.mockClear();
    setAmbientGlow.mockClear();
    player.settings.upscalePreset = "off";
    player.settings.ambientGlow = "off";
  });

  it("offers the upscaling presets and sends the chosen one to the player", () => {
    const { container, getByText, unmount } = render(SettingsPanel);
    const buttons = [...container.querySelectorAll("[aria-label=Upscaling] button")];
    expect(buttons.map((button) => [button.textContent, button.getAttribute("title"), button.getAttribute("aria-pressed")])).toEqual([
      ["Off", null, "true"],
      ["Sharpen", null, "false"],
      ["FSR", null, "false"],
      ["Anime4K", "For cartoons. It can make HDR films darker.", "false"],
    ]);
    getByText("FSR").click();
    expect(setUpscalePreset).toHaveBeenCalledWith("fsr");
    unmount();
  });

  it("marks the saved upscaling preset as pressed", () => {
    player.settings.upscalePreset = "anime4k";
    const { container, unmount } = render(SettingsPanel);
    const pressed = [...container.querySelectorAll("[aria-label=Upscaling] button[aria-pressed='true']")].map(
      (button) => button.textContent,
    );
    expect(pressed).toEqual(["Anime4K"]);
    unmount();
  });

  it("offers the ambient glow strengths and sends the chosen one to the player", () => {
    player.settings.ambientGlow = "medium";
    const { container, getByText, unmount } = render(SettingsPanel);
    const buttons = [...container.querySelectorAll('[aria-label="Ambient glow"] button')];
    expect(buttons.map((button) => button.textContent)).toEqual(["Off", "Soft", "Medium", "Strong"]);
    expect(buttons.map((button) => button.getAttribute("aria-pressed"))).toEqual(["false", "false", "true", "false"]);
    getByText("Strong").click();
    expect(setAmbientGlow).toHaveBeenCalledWith("strong");
    unmount();
  });
});

describe("About shows the license and third-party notices", () => {
  it("shows the GoosePlayer icon next to the name", () => {
    const { container, unmount } = render(SettingsPanel);
    const about = container.querySelector("#settings-about");
    const icon = about?.querySelector("img.about-icon");
    expect(icon?.getAttribute("alt")).toBe("GoosePlayer icon");
    // Vite inlines the small SVG asset as a data URI.
    expect(icon?.getAttribute("src")).toMatch(/^data:image\/svg\+xml,/);
    unmount();
  });

  it("displays the MIT license text at the bottom of About", () => {
    const { container, unmount } = render(SettingsPanel);
    const about = container.querySelector("#settings-about");
    expect(about?.textContent).toContain("MIT License");
    expect(about?.textContent).toContain("Copyright (c) 2026 GoosePlayer contributors");
    expect(about?.textContent).toContain("Permission is hereby granted, free of charge");
    unmount();
  });

  it("displays the third-party notices text at the bottom of About", () => {
    const { container, unmount } = render(SettingsPanel);
    const about = container.querySelector("#settings-about");
    expect(about?.querySelectorAll("details.legal-block").length).toBe(2);
    expect(about?.textContent).toContain("Third-party notices");
    expect(about?.textContent).toContain("libmpv-2.dll");
    expect(about?.textContent).toContain("LGPL 2.1 or later");
    unmount();
  });
});
