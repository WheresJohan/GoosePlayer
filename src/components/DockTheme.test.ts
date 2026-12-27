import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { DEFAULT_SETTINGS, type DockTheme, type Settings } from "../lib/types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({}) }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({}) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import Dock from "./Dock.svelte";
import DockThemeRow from "./DockThemeRow.svelte";
import QueuePanel from "./QueuePanel.svelte";
import { player } from "../lib/player.svelte";

const props = {
  paused: true,
  position: 30,
  duration: 120,
  volume: 80,
  muted: false,
  chapters: [],
  abA: null,
  abB: null,
  subtitleActive: false,
  visible: true,
  onPlay: vi.fn(),
  onSeek: vi.fn(),
  onTime: vi.fn(),
  onVolume: vi.fn(),
  onSubtitles: vi.fn(),
  onSettings: vi.fn(),
  onFullscreen: vi.fn(),
  onHover: vi.fn(),
};

beforeEach(() => {
  vi.useFakeTimers();
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (command, args) =>
    command === "save_settings" ? structuredClone((args as { settings: Settings }).settings) : null,
  );
  player.settings = structuredClone(DEFAULT_SETTINGS);
  player.queue = [];
  player.queueIndex = -1;
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("dock theme", () => {
  it("is minimal by default and classic on request", async () => {
    const view = render(Dock, { props });
    const dock = view.getByRole("toolbar");
    expect(dock.classList.contains("minimal")).toBe(true);
    await view.rerender({ dockTheme: "classic" });
    expect(dock.classList.contains("minimal")).toBe(false);
  });

  it("saves the choice in both directions", async () => {
    const { getByRole } = render(DockThemeRow);
    for (const [label, value] of [["Classic", "classic"], ["Minimal", "minimal"]] as const) {
      await fireEvent.click(getByRole("button", { name: label }));
      expect(getByRole("button", { name: label }).getAttribute("aria-pressed")).toBe("true");
      await vi.advanceTimersByTimeAsync(300);
      const save = mocks.invoke.mock.calls.filter(([command]) => command === "save_settings").at(-1);
      expect((save?.[1] as { settings: Settings }).settings.dockTheme).toBe(value);
    }
  });
});

describe("dock size", () => {
  it.each([[640, 1.4, 616 / 600], [800, 1.4, 752 / 700], [1280, 1.4, 1.4], [640, 0.8, 0.8]])(
    "fits a %ipx window at size %f",
    (width, dockScale, expected) => {
      vi.stubGlobal("innerWidth", width);
      const { getByRole } = render(Dock, { props: { ...props, dockScale } });
      vi.unstubAllGlobals();
      expect(Number(getByRole("toolbar").style.getPropertyValue("--dock-scale"))).toBeCloseTo(expected);
    },
  );
});

describe("queue button", () => {
  it("shows the empty state for an empty queue", () => {
    const { getByText, queryByRole } = render(QueuePanel);
    expect(getByText("Nothing queued")).not.toBeNull();
    expect(getByText(/The queue is empty\./)).not.toBeNull();
    expect(queryByRole("option")).toBeNull();
  });

  it.each<DockTheme>(["minimal", "classic"])("opens the queue from the %s dock", async (dockTheme) => {
    const onQueue = vi.fn();
    const { getByRole } = render(Dock, { props: { ...props, dockTheme, onQueue } });
    await fireEvent.click(getByRole("button", { name: "Play queue" }));
    expect(onQueue).toHaveBeenCalledTimes(1);
    expect(props.onPlay).not.toHaveBeenCalled();
  });

  it("says when nothing follows the playing video", async () => {
    const entry = (name: string) => ({ path: `C:\\Media\\${name}.mkv`, name, duration: 100 });
    player.queue = [entry("A")];
    player.queueIndex = 0;
    const note = "Nothing is queued after this video.";
    const { queryByText, findByText } = render(QueuePanel);
    expect(queryByText(note)).not.toBeNull();
    player.queue = [entry("A"), entry("B")];
    await findByText("B");
    expect(queryByText(note)).toBeNull();
  });
});
