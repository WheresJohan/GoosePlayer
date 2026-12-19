import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({}) }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setTitle: async () => undefined }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import { player } from "./player.svelte";
import { ui, notify } from "./state.svelte";

const A = "C:\\Media\\A.mkv";
const B = "C:\\Media\\B.mkv";

let resumeMap: Record<string, number | null>;
let loadedPath = "";
let seeks: { path: string; seconds: number }[];
let clears: string[];
let timePos: number | null;
let seekGate: Promise<void> | null;
let lookupGates: Record<string, Promise<number | null> | undefined>;
let lookupCalled: string[];

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

beforeEach(() => {
  resumeMap = {};
  loadedPath = "";
  seeks = [];
  clears = [];
  timePos = null;
  seekGate = null;
  lookupGates = {};
  lookupCalled = [];
  ui.toasts = [];
  ui.countdown = null;
  player.settings = structuredClone(DEFAULT_SETTINGS);
  player.queue = [];
  player.queueIndex = -1;
  player.hasFile = false;
  player.path = "";
  player.name = "";
  player.title = "";
  player.position = 0;
  player.duration = 0;
  player.paused = true;
  player.history = [];
  (player as unknown as { failedEntries: Set<string> }).failedEntries.clear();
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (command: string, args?: unknown) => {
    const payload = (args ?? {}) as Record<string, unknown>;
    if (command === "plan_open") {
      const path = String(payload.path);
      return {
        kind: "video",
        queue: [{ path, name: path.split("\\").pop(), duration: null }],
        index: 0,
        folder: null,
      };
    }
    if (command === "mpv_load") {
      loadedPath = String(payload.path);
      return null;
    }
    if (command === "mpv_command") {
      if (payload.name === "seek") {
        const seconds = Number((payload.args as unknown[])[0]);
        seeks.push({ path: loadedPath, seconds });
        if (seekGate) await seekGate;
      }
      return null;
    }
    if (command === "mpv_get_property") {
      const name = payload.name;
      if (name === "time-pos") return timePos;
      return null;
    }
    if (command === "mpv_set_property") return null;
    if (command === "history_resume") {
      const source = String(payload.source);
      lookupCalled.push(source);
      if (lookupGates[source]) return await lookupGates[source];
      return resumeMap[source] ?? null;
    }
    if (command === "get_resume") return null;
    if (command === "history_clear_one") {
      clears.push(String(payload.source));
      return null;
    }
    if (command === "timing_reset") return { delay: 0, speed: 1 };
    if (command === "timing_restore") return { found: false };
    if (command === "close_file") return null;
    return null;
  });
});

afterEach(() => {
  ui.toasts = [];
});

async function openAndLoad(path: string) {
  await player.openPath(path);
  await (player as unknown as { onFileLoaded(): Promise<void> }).onFileLoaded();
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

describe("Paused filters are bound to their playback session", () => {
  it("paused: an EOF crop awaiting vf must not seek B to the end of A", async () => {
    player.settings.autoplayNext = false;
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    player.paused = false;
    await player.startAutoCrop();
    expect(player.picture.autoCrop).toBe(true);
    const gate = deferred<void>();
    const original = mocks.invoke.getMockImplementation()!;
    let held = false;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (!held && cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf") {
        held = true;
        await gate.promise;
      }
      return original(cmd, args);
    });
    player.paused = true;
    const slow = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === "mpv_get_property" && (args as { name?: string })?.name === "time-pos") {
        return loadedPath === A ? 75 : 22;
      }
      return slow(cmd, args);
    });
    const old = (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await vi.waitFor(() => expect(held).toBe(true));
    await openAndLoad(B);
    player.duration = 120;
    player.position = 22;
    expect(player.ended).toBe(false);
    expect(player.path).toBe(B);
    const loaded = mocks.invoke.mock.calls.filter(([cmd]) => cmd === "mpv_load");
    mocks.invoke.mockClear();
    gate.resolve();
    await old;
    await tick();
    expect(loaded.length).toBeGreaterThan(0);
    expect(
      mocks.invoke.mock.calls.filter(([cmd]) => cmd === "clear_resume" || cmd === "history_record"),
    ).toEqual([]);
    expect(player.ended).toBe(false);
    expect(seeks.filter((entry) => entry.path === B)).toEqual([]);
  });

  it("late: a deliberate seek and play while EOF cleanup awaits vf must not mark A finished again", async () => {
    player.settings.autoplayNext = false;
    player.settings.afterPlayback = "nothing";
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    player.paused = false;
    await player.startAutoCrop();
    expect(player.picture.autoCrop).toBe(true);
    const gate = deferred<void>();
    const original = mocks.invoke.getMockImplementation()!;
    let held = false;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (!held && cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf") {
        held = true;
        await gate.promise;
      }
      return original(cmd, args);
    });
    player.paused = true;
    const slow = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === "mpv_get_property" && (args as { name?: string })?.name === "time-pos") {
        return loadedPath === A ? 75 : 22;
      }
      return slow(cmd, args);
    });
    const old = (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await vi.waitFor(() => expect(held).toBe(true));
    await player.seekTo(30);
    await player.togglePlay();
    player.paused = false;
    player.position = 31;
    expect(player.ended).toBe(false);
    expect(player.path).toBe(A);
    mocks.invoke.mockClear();
    gate.resolve();
    await old;
    await tick();
    expect(
      mocks.invoke.mock.calls.filter(([cmd]) => cmd === "clear_resume" || cmd === "history_record"),
    ).toEqual([]);
    expect(player.ended).toBe(false);
    expect(seeks.filter((entry) => entry.path === B)).toEqual([]);
  });

  it("late: a deliberate same-file seek alone while EOF cleanup awaits vf cancels old completion", async () => {
    player.settings.autoplayNext = false;
    player.settings.afterPlayback = "nothing";
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    player.paused = false;
    await player.startAutoCrop();
    const gate = deferred<void>();
    const original = mocks.invoke.getMockImplementation()!;
    let held = false;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (!held && cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf") {
        held = true;
        await gate.promise;
      }
      return original(cmd, args);
    });
    player.paused = true;
    timePos = 75;
    const old = (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await vi.waitFor(() => expect(held).toBe(true));
    await player.seekTo(30);
    expect(player.ended).toBe(false);
    mocks.invoke.mockClear();
    gate.resolve();
    await old;
    await tick();
    expect(
      mocks.invoke.mock.calls.filter(([cmd]) => cmd === "clear_resume" || cmd === "history_record"),
    ).toEqual([]);
    expect(player.ended).toBe(false);
  });

  it("late: explicit Replay while EOF cleanup awaits vf cancels old completion", async () => {
    player.settings.autoplayNext = false;
    player.settings.afterPlayback = "nothing";
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    player.paused = false;
    await player.startAutoCrop();
    const gate = deferred<void>();
    const original = mocks.invoke.getMockImplementation()!;
    let held = false;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (!held && cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf") {
        held = true;
        await gate.promise;
      }
      return original(cmd, args);
    });
    player.paused = true;
    timePos = 75;
    const old = (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await vi.waitFor(() => expect(held).toBe(true));
    await player.replay();
    expect(player.ended).toBe(false);
    mocks.invoke.mockClear();
    gate.resolve();
    await old;
    await tick();
    expect(
      mocks.invoke.mock.calls.filter(([cmd]) => cmd === "clear_resume" || cmd === "history_record"),
    ).toEqual([]);
    expect(player.ended).toBe(false);
  });

  it("paused: a pending filter restore cannot seek a reopened A after A -> B -> A", async () => {
    await openAndLoad(A);
    player.duration = 75;
    player.position = 45;
    player.paused = true;
    timePos = 45;
    const gate = deferred<void>();
    const original = mocks.invoke.getMockImplementation()!;
    let held = false;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (
        !held &&
        cmd === "mpv_set_property" &&
        (args as { name?: string })?.name === "vf"
      ) {
        held = true;
        await gate.promise;
      }
      return original(cmd, args);
    });
    const crop = player.startAutoCrop();
    await vi.waitFor(() => expect(held).toBe(true));
    timePos = 5;
    await openAndLoad(B);
    player.duration = 75;
    player.position = 0;
    player.paused = false;
    timePos = 22;
    await openAndLoad(A);
    player.duration = 75;
    player.position = 22;
    player.paused = false;
    seeks = [];
    gate.resolve();
    await crop;
    await wait(180);
    expect(seeks.filter((entry) => entry.path === A && Math.abs(entry.seconds - 45) < 0.1)).toEqual([]);
    expect(player.position).toBe(22);
  });

  it("paused: a newer same-file seek cancels filter restoration", async () => {
    await openAndLoad(A);
    player.duration = 75;
    player.position = 45;
    player.paused = true;
    timePos = 45;
    const crop = player.startAutoCrop();
    await vi.waitFor(() =>
      expect(
        mocks.invoke.mock.calls.some(
          ([cmd, args]) =>
            cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf",
        ),
      ).toBe(true),
    );
    await wait(30);
    timePos = 30;
    await player.seekTo(30);
    await wait(250);
    await crop;
    expect(seeks.some((entry) => entry.path === A && Math.abs(entry.seconds - 45) < 0.1)).toBe(false);
    expect(player.position).toBe(30);
  });

  it("paused: a newer filter cancels pending restoration", async () => {
    await openAndLoad(A);
    player.duration = 75;
    player.position = 45;
    player.paused = true;
    timePos = 45;
    const crop = player.startAutoCrop();
    await vi.waitFor(() =>
      expect(
        mocks.invoke.mock.calls.some(
          ([cmd, args]) =>
            cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf",
        ),
      ).toBe(true),
    );
    await wait(30);
    timePos = 45.5;
    const flip = player.flip("h");
    await wait(250);
    await Promise.all([crop, flip]);
    expect(seeks.some((entry) => entry.path === A && Math.abs(entry.seconds - 45) < 0.1)).toBe(false);
  });

  it("paused: playing cancels pending restoration", async () => {
    await openAndLoad(A);
    player.duration = 75;
    player.position = 45;
    player.paused = true;
    timePos = 45;
    const crop = player.startAutoCrop();
    await vi.waitFor(() =>
      expect(
        mocks.invoke.mock.calls.some(
          ([cmd, args]) =>
            cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf",
        ),
      ).toBe(true),
    );
    await wait(30);
    timePos = 45.5;
    await player.togglePlay();
    await wait(250);
    await crop;
    expect(seeks.some((entry) => entry.path === A && Math.abs(entry.seconds - 45) < 0.1)).toBe(false);
  });

  it("paused: genuine decoder drift is still corrected", async () => {
    await openAndLoad(A);
    player.duration = 75;
    player.position = 45;
    player.paused = true;
    timePos = 45;
    const crop = player.startAutoCrop();
    await vi.waitFor(() =>
      expect(
        mocks.invoke.mock.calls.some(
          ([cmd, args]) =>
            cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf",
        ),
      ).toBe(true),
    );
    timePos = 45.5;
    await vi.waitFor(
      () => expect(seeks.some((entry) => entry.path === A && Math.abs(entry.seconds - 45) < 0.1)).toBe(true),
      { timeout: 1500 },
    );
    await crop;
    expect(seeks).toContainEqual({ path: A, seconds: 45 });
  });
});
