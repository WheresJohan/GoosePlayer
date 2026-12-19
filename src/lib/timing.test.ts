import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(
    async (_command: string, _args?: Record<string, unknown>): Promise<unknown> => null,
  ),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    theme: async () => "dark",
    onThemeChanged: async () => () => undefined,
    setTitle: async () => undefined,
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => undefined,
  observeProperties: async () => undefined,
}));

import { isLocalMediaPath } from "./timing";
import { player } from "./player.svelte";

type TrackSeed = {
  id: number;
  type: string;
  title: string;
  lang: string;
  codec: string;
  selected: boolean;
  external: boolean;
  default: boolean;
  image: boolean;
  albumart: boolean;
};

// One video track (selected) and one external subtitle track (selected), so
// a fresh load finds its pair right away without the poll loop.
const tracks: TrackSeed[] = [
  {
    id: 1,
    type: "video",
    title: "",
    lang: "",
    codec: "h264",
    selected: true,
    external: false,
    default: false,
    image: false,
    albumart: false,
  },
  {
    id: 2,
    type: "sub",
    title: "Forced",
    lang: "en",
    codec: "subrip",
    selected: true,
    external: true,
    default: false,
    image: false,
    albumart: false,
  },
];

let timingAnswer: { found: boolean; delay?: number; speed?: number } = { found: false };

function installInvoke() {
  mocks.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command === "mpv_get_property") {
      const name = String(args?.name ?? "");
      const format = String(args?.format ?? "string");
      if (name === "track-list/count") return 2;
      const indexed = /^track-list\/(\d+)\/(\w+)$/.exec(name);
      if (indexed) {
        const track = tracks[Number(indexed[1])];
        const key = indexed[2] as keyof TrackSeed;
        if (!track || !(key in track)) return null;
        const value = track[key];
        if (format === "flag") return Boolean(value);
        if (format === "int64") return Number(value);
        return String(value ?? "");
      }
      const simple: Record<string, unknown> = {
        "sub-delay": 0,
        "sub-speed": 1,
        duration: 10,
        width: 640,
        height: 360,
        pause: false,
        "chapter-list/count": 0,
      };
      if (name in simple) return simple[name];
      return null;
    }
    if (command === "mpv_set_property") return null;
    if (command === "timing_reset") return { delay: 0, speed: 1 };
    if (command === "timing_restore") return timingAnswer;
    return null;
  });
}

function resetCalls(): number {
  return mocks.invoke.mock.calls.filter((call) => call[0] === "timing_reset").length;
}

function callIndex(command: string, name?: string, value?: string): number {
  return mocks.invoke.mock.calls.findIndex((call) => {
    if (call[0] !== command) return false;
    if (command !== "mpv_set_property") return true;
    const args = call[1] as unknown as { name: string; value: string };
    return args.name === name && args.value === value;
  });
}

describe("isLocalMediaPath", () => {
  it("calls a Windows path a file", () => {
    expect(isLocalMediaPath("C:\\Video\\A.mkv")).toBe(true);
  });

  it("calls a stream address not a file", () => {
    expect(isLocalMediaPath("https://example.com/stream.m3u8")).toBe(false);
    expect(isLocalMediaPath("http://127.0.0.1:8080/A.mkv")).toBe(false);
  });

  it("calls an empty string nothing", () => {
    expect(isLocalMediaPath("")).toBe(false);
  });
});

describe("timing reset on file load", () => {
  const hidden = player as unknown as {
    onFileLoaded(): Promise<void>;
    timingToken: number;
  };

  beforeEach(() => {
    mocks.invoke.mockClear();
    installInvoke();
    timingAnswer = { found: false };
    player.subDelay = 0;
    player.subSpeed = 1;
    player.path = "C:\\Video\\A.mkv";
    player.hasFile = true;
    player.queue = [];
    player.queueIndex = -1;
  });

  it("resets the engine before the remembered pair comes back, then restores it", async () => {
    timingAnswer = { found: true, delay: -2.4, speed: 1.0427 };
    await hidden.onFileLoaded();
    const reset = callIndex("timing_reset");
    const restore = callIndex("timing_restore");
    expect(reset).toBeGreaterThanOrEqual(0);
    expect(restore).toBeGreaterThanOrEqual(0);
    expect(reset).toBeLessThan(restore);
    expect(resetCalls()).toBe(1);
    expect(player.subDelay).toBeCloseTo(-2.4, 6);
    expect(player.subSpeed).toBeCloseTo(1.0427, 6);
  });

  it("resets again with no saved row and keeps plain timing", async () => {
    // The state Test A's restore left behind: a pair already applied.
    player.subDelay = -2.4;
    player.subSpeed = 1.0427;
    timingAnswer = { found: false };
    await hidden.onFileLoaded();
    expect(resetCalls()).toBe(1);
    expect(player.subDelay).toBe(0);
    expect(player.subSpeed).toBe(1);
  });

  it("a track change restores the pair but never resets the timing", async () => {
    timingAnswer = { found: true, delay: -2.4, speed: 1.0427 };
    mocks.invoke.mockClear();
    await player.setSubtitleTrack(2);
    expect(resetCalls()).toBe(0);
    expect(callIndex("timing_restore")).toBeGreaterThanOrEqual(0);
    expect(player.subDelay).toBeCloseTo(-2.4, 6);
    expect(player.subSpeed).toBeCloseTo(1.0427, 6);
  });

  it("a stream load resets but never asks for a remembered pair", async () => {
    player.path = "https://example.com/stream.m3u8";
    timingAnswer = { found: true, delay: -2.4, speed: 1.0427 };
    await hidden.onFileLoaded();
    expect(resetCalls()).toBe(1);
    expect(mocks.invoke.mock.calls.some((call) => call[0] === "timing_restore")).toBe(false);
    expect(player.subDelay).toBe(0);
    expect(player.subSpeed).toBe(1);
  });
});
