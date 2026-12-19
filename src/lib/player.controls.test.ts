import { beforeEach, describe, expect, it, vi } from "vitest";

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

import { player } from "./player.svelte";
import { ui } from "./state.svelte";

/** Every call to the engine, as "name value". */
const engine = () =>
  mocks.invoke.mock.calls
    .filter(([command]) => command === "mpv_set_property" || command === "mpv_command")
    .map(([, args]) => {
      const { name, value, args: rest } = args as { name: string; value?: string; args?: unknown[] };
      return `${name} ${value ?? rest?.join(" ")}`;
    });

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.invoke.mockResolvedValue(null);
  ui.toasts = [];
});

describe("deinterlace", () => {
  it("says on and off, as the engine gets it", async () => {
    player.picture.deinterlace = false;
    await player.toggleDeinterlace();
    expect(engine()).toContain("deinterlace yes");
    expect(ui.toasts.at(-1)?.text).toBe("Deinterlace on");
    await player.toggleDeinterlace();
    expect(engine()).toContain("deinterlace no");
    expect(ui.toasts.at(-1)?.text).toBe("Deinterlace off");
  });

  it("draws a paused picture again, and leaves a playing film alone", async () => {
    player.paused = true;
    await player.toggleDeinterlace();
    expect(engine()).toEqual(["deinterlace yes", "seek 0 relative+exact"]);
    mocks.invoke.mockClear();
    player.paused = false;
    await player.toggleDeinterlace();
    expect(engine()).toEqual(["deinterlace no"]);
  });
});

describe("the chapter rules", () => {
  it("skips a recap that follows the skipped intro", async () => {
    const at = (position: number) => (player as unknown as { updateChapterSkip(p: number): void }).updateChapterSkip(position);
    player.chapters = [
      { time: 0, title: "Opening" },
      { time: 10, title: "Recap" },
      { time: 20, title: "Part A" },
    ];
    player.duration = 60;
    player.settings.skipIntro = true;
    player.settings.skipRecap = true;
    at(0.1);
    at(10);
    at(20);
    expect(engine()).toEqual(["seek 10 absolute+exact", "seek 20 absolute+exact"]);
    // Going back by hand into the recap plays it.
    mocks.invoke.mockClear();
    await player.seekTo(12);
    at(12);
    expect(engine()).toEqual(["seek 12 absolute+exact"]);
  });
});
