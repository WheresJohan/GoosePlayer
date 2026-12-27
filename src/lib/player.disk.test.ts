import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({}) }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setTitle: async () => undefined }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import type { HistoryEntry } from "./history";
import { recentMenu } from "./itemMenus";
import { player } from "./player.svelte";
import { queueStore } from "./queueStore";
import { ui } from "./state.svelte";

const A = "V:\\A.mkv";
const B = "V:\\B.mkv";
const MINE = "C:\\Mine.mkv";
type Args = Record<string, unknown>;
type Inside = {
  onEnded(): Promise<void>;
  onFileLoaded(): Promise<void>;
  onPlaybackError(): void;
};
const inside = player as unknown as Inside;

/** The disk at V: now, whether the playing one was removed, and its videos' length. */
let disk: string | null = "one";
let lost = false;
let duration = 120;
let legacy: unknown = null;
let away: string[] = [];
let saved: { source: string; title: string; kind?: string }[] = [];

const calls = (name: string) =>
  mocks.invoke.mock.calls.filter(([command]) => command === name).map(([, args]) => args as Args);
const loaded = () => calls("mpv_load").map((args) => args.path);
const seeks = () =>
  calls("mpv_command").filter((args) => args.name === "seek").map((args) => (args.args as unknown[])[0]);
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const kinds = () => player.queue.map((item) => item.kind);
const entry = (volume: string | undefined, over: Partial<HistoryEntry> = {}): HistoryEntry => ({
  id: 1, source: A, title: "A", kind: "file", position: 70, duration: 120, updated: 1, volume, ...over,
});

beforeEach(() => {
  disk = "one";
  lost = false;
  duration = 120;
  legacy = null;
  away = [];
  saved = [];
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (name, raw) => {
    const args = (raw ?? {}) as Args;
    switch (name) {
      case "source_disks":
        return (args.paths as string[]).map((path) => (path.startsWith("V:") ? disk : "c"));
      case "mpv_load":
        if (args.expectedVolume && args.expectedVolume !== (args.path === MINE ? "c" : disk)) return "volume_refused";
        return null;
      case "source_lost":
        return lost;
      case "legacy_resume":
        return legacy;
      case "library_offline_sources":
        return away;
      case "mpv_get_property":
        return args.name === "duration" ? duration : null;
      case "plan_open": {
        const paths = args.path === MINE ? [MINE] : [A, B];
        const queue = paths.map((path) => ({ path, name: path, duration: null }));
        return { kind: "video", queue, index: paths.indexOf(args.path as string), folder: "V:\\" };
      }
      case "queue_set":
        saved = args.items as typeof saved;
        return null;
      case "queue_get":
        return saved.map((row, id) => ({ id, position: id, kind: "", ...row }));
      default:
        return null;
    }
  });
  ui.toasts = [];
  Object.assign(player.settings, {
    openInNewWindow: false, resumeEnabled: true, autoplayNext: true, repeat: "off", afterPlayback: "nothing",
  });
  player.queue = [];
  player.queueIndex = -1;
  player.path = "";
  player.hasFile = false;
  queueStore.replaceFromPlayback([], -1, false);
});

describe("a disk that is removed while its video plays", () => {
  const play = async () => {
    await player.openPath(A);
    await settle();
    await inside.onFileLoaded();
    player.position = 70;
    mocks.invoke.mockClear();
  };

  it("does not finish the video, start the next one or shut down", async () => {
    await play();
    player.settings.afterPlayback = "shutdown";
    lost = true;
    await inside.onEnded();
    expect(calls("history_record")).toEqual([]);
    expect(calls("clear_resume")).toEqual([]);
    expect(loaded()).toEqual([]);
    expect(calls("shutdown_pc")).toEqual([]);
    expect(player.hasFile).toBe(false);
    expect(calls("close_file")).toHaveLength(1);
    expect(ui.toasts.at(-1)?.text).toMatch(/was disconnected\. Your place in the video is kept/);
  });

  it("saves the place before Home closes the file", async () => {
    await play();
    await player.goHome();
    const order = mocks.invoke.mock.calls.map(([name]) => name);
    expect(order.indexOf("flush_resume")).toBeGreaterThanOrEqual(0);
    expect(order.indexOf("flush_resume")).toBeLessThan(order.indexOf("close_file"));
  });

  it("still finishes a video that really ended, and plays the next one", async () => {
    await play();
    await inside.onEnded();
    expect(calls("history_record").at(0)?.record).toMatchObject({ source: A, position: 120, duration: 120 });
    expect(calls("clear_resume")).toHaveLength(1);
    expect(loaded()).toEqual([B]);
  });
});

describe("a Recent or History entry", () => {
  it("does not play a file of another disk, and does play on its own", async () => {
    disk = "two";
    expect(await player.openAt(A, 70, "one")).toBe(false);
    expect(loaded()).toEqual([]);
    expect(ui.toasts.at(-1)?.text).toMatch(/Not played: V:\\A\.mkv.*Connect the original disk/);
    disk = null;
    expect(await player.openAt(A, 70, "one")).toBe(false);

    // The refused position is not used for another start of the path.
    disk = "two";
    await player.openPath(A);
    await inside.onFileLoaded();
    expect(seeks()).toEqual([]);

    disk = "one";
    expect(await player.openAt(A, 70, "one")).toBe(true);
    await inside.onFileLoaded();
    expect(seeks()).toEqual([70]);
  });

  it("is queued from the menu only from its own disk", async () => {
    await player.openPath(MINE);
    const add = () =>
      recentMenu(entry("one"), null, () => undefined).flat().find((item) => item.label === "Add to queue")!.run();
    disk = "two";
    add();
    await settle();
    expect(player.queue.map((item) => item.path)).toEqual([MINE]);
    disk = "one";
    add();
    await settle();
    expect(player.queue.map((item) => item.path)).toEqual([MINE, A]);
    expect(kinds()).toEqual(["disk:c", "disk:one"]);
  });

  it("of an older version plays, but resumes only the video it was saved for", async () => {
    legacy = { position: 70, different: false };
    expect(await player.openAt(A, 70, "")).toBe(true);
    await inside.onFileLoaded();
    expect(calls("legacy_resume")).toEqual([{ path: A, duration: 120, asked: true }]);
    expect(seeks()).toEqual([70]);

    mocks.invoke.mockClear();
    legacy = { position: null, different: true };
    duration = 60;
    await player.openAt(A, 70, "");
    await inside.onFileLoaded();
    expect(seeks()).toEqual([]);
    expect(ui.toasts.at(-1)?.text).toContain("another video than the one in Recent");
  });

  it("of an older version is refused while its tracked folder is on another disk", async () => {
    away = ["V:\\"];
    expect(await player.openAt(A, 70, "")).toBe(false);
    expect(loaded()).toEqual([]);
  });

  it("opens in a new window with the disk that was checked", async () => {
    await player.openPath(MINE);
    player.settings.openInNewWindow = true;
    await player.openAt(A, 70, "one");
    disk = "two";
    await player.openAt(A, 70, "one");
    expect(calls("open_in_new_window")).toEqual([{ path: A, disk: "one" }]);
  });
});

describe("the queue", () => {
  it("remembers the disk of its files, also over a restart", async () => {
    await player.openPath(A);
    await settle();
    expect(kinds()).toEqual(["disk:one", "disk:one"]);
    expect(saved.map((row) => row.kind)).toEqual(["disk:one", "disk:one"]);

    disk = "two";
    await player.nextFile();
    expect(loaded()).toEqual([A]);

    queueStore.clearPlayback();
    await queueStore.load();
    await player.playQueueIndex(1);
    expect(loaded()).toEqual([A]);
    disk = "one";
    await player.playQueueIndex(1);
    expect(loaded()).toEqual([A, B]);
  });

  it("does not take the disk of now for entries of an older version", async () => {
    saved = [{ source: A, title: "A" }];
    const start = player as unknown as { queueHydrated: boolean };
    start.queueHydrated = false;
    await player.hydrateQueue();
    expect(kinds()).toEqual(["library"]);
    away = ["V:\\"];
    await player.playQueueIndex(0);
    expect(loaded()).toEqual([]);
    away = [];
    await player.playQueueIndex(0);
    expect(loaded()).toEqual([A]);
  });

  it("plays what is on the other disk when it is opened on purpose", async () => {
    await player.openPath(A);
    await settle();
    disk = "two";
    expect(await player.openPath(A)).toBe(true);
    await settle();
    expect(loaded()).toEqual([A, A]);
    expect(kinds()).toEqual(["disk:two", "disk:two"]);
  });
});

it("does not reuse a delegated Recent seek on a replacement disk", async () => {
  await player.openPath(MINE);
  player.settings.openInNewWindow = true;
  expect(await player.openAt(A, 70, "one")).toBe(true);
  expect(calls("open_in_new_window")).toEqual([{ path: A, disk: "one" }]);
  player.settings.openInNewWindow = false;
  disk = "two";
  await player.openPath(A);
  await inside.onFileLoaded();
  expect(seeks()).toEqual([]);
});

it("keeps the selected Recent disk through planning", async () => {
  mocks.invoke.mockResolvedValueOnce(["one"]);
  disk = "two";
  expect(await player.openAt(A, 70, "one")).toBe(false);
  expect(loaded()).toEqual([]);
});

function hold(command: string, occurrence = 1) {
  const invoke = mocks.invoke.getMockImplementation()!;
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  let reached!: () => void;
  const pending = new Promise<void>((resolve) => { reached = resolve; });
  mocks.invoke.mockImplementation(async (name, args) => {
    if (name === command && --occurrence === 0) {
      reached();
      await wait;
    }
    return invoke(name, args);
  });
  return { pending, release };
}

it("refuses a swap after planning without disturbing the current queue or leaking a seek", async () => {
  await player.openPath(B);
  await settle();
  await inside.onFileLoaded();
  const queue = player.queue;
  const entries = queueStore.state.entries;
  const current = saved;
  mocks.invoke.mockClear();
  const plan = hold("plan_open");
  const opening = player.openAt(A, 70, "one");
  await plan.pending;
  disk = "two";
  plan.release();
  expect(await opening).toBe(false);
  await settle();
  expect(player.path).toBe(B);
  expect(player.queueIndex).toBe(1);
  expect(queueStore.state.currentIndex).toBe(1);
  expect(player.queue).toBe(queue);
  expect(queueStore.state.entries).toBe(entries);
  expect(saved).toBe(current);
  expect(calls("queue_set")).toEqual([]);
  expect(loaded()).toEqual([]);
  await player.openPath(A);
  await inside.onFileLoaded();
  expect(seeks()).toEqual([]);
});

it.each(["edit", "play"])("a newer %s wins while the selected disk is checked", async (action) => {
  await player.openPath(MINE);
  await settle();
  const check = hold("source_disks", 2);
  const opening = player.openAt(A, 70, "one");
  await check.pending;
  if (action === "edit") player.enqueueItem({ path: B, name: B, duration: null });
  else await player.openPath(B);
  await settle();
  const entries = queueStore.state.entries;
  check.release();
  expect(await opening).toBe(false);
  expect(queueStore.state.entries).toBe(entries);
  expect(player.queue.map((item) => item.path)).toEqual(action === "edit" ? [MINE, B] : [A, B]);
  expect(loaded()).toEqual(action === "edit" ? [MINE] : [MINE, B]);
});

it.each([false, true])("isolates a pending delegation from same-path playback (explicit: %s)", async (explicit) => {
  await player.openPath(MINE);
  await settle();
  player.settings.openInNewWindow = true;
  const child = hold("open_in_new_window");
  const delegated = player.openAt(A, 70, "one");
  await child.pending;
  player.settings.openInNewWindow = false;
  if (explicit) {
    const check = hold("source_disks");
    const local = player.openAt(A, 35, "one");
    await check.pending;
    child.release();
    await delegated;
    check.release();
    expect(await local).toBe(true);
  } else {
    disk = "two";
    await player.openPath(A);
    child.release();
    await delegated;
  }
  await inside.onFileLoaded();
  expect(seeks()).toEqual(explicit ? [35] : []);
});

it("rechecks the selected disk on subsequent queue playback", async () => {
  await player.openAt(A, 70, "one");
  await settle();
  expect(kinds()[0]).toBe("disk:one");
  await player.playQueueIndex(1);
  disk = "two";
  await player.playQueueIndex(0);
  expect(loaded()).toEqual([A, B]);
});

it("late disk naming cannot relabel a newer queue at the same paths", async () => {
  const old = hold("source_disks");
  await player.openPath(A);
  await old.pending;
  const next = hold("source_disks");
  await player.openPath(B);
  await next.pending;
  old.release();
  await settle();
  disk = "two";
  next.release();
  await settle();
  expect(kinds()).toEqual(["disk:two", "disk:two"]);
});

it("finishing disk naming of the current queue does not cancel a newer Recent open", async () => {
  const old = hold("source_disks");
  await player.openPath(MINE);
  await old.pending;
  const plan = hold("plan_open");
  const result = player.openAt(A, 70, "one");
  await plan.pending;
  old.release();
  await settle();
  plan.release();
  expect(await result).toBe(true);
  expect(loaded()).toEqual([MINE, A]);
});

it("refuses a replacement after the final page check during flush", async () => {
  await player.openPath(MINE);
  await settle();
  mocks.invoke.mockClear();
  const flush = hold("flush_resume");
  const opening = player.openAt(A, 70, "one");
  await flush.pending;
  disk = "two";
  flush.release();
  expect(await opening).toBe(false);
  expect(calls("mpv_load")).toMatchObject([{ path: A, expectedVolume: "one" }]);
  expect(player.hasFile).toBe(false);
  expect(player.path).toBe("");
  await settle();
  expect(calls("close_file")).toEqual([]);
  expect(player.queue).toEqual([]);
  expect(player.queueIndex).toBe(-1);
  expect(queueStore.state.entries).toEqual([]);
  expect(queueStore.state.currentIndex).toBe(-1);
  expect(calls("queue_set")).toEqual([]);
  expect(saved.map((row) => row.source)).toEqual([MINE]);
  expect(seeks()).toEqual([]);
  expect(calls("clear_resume")).toEqual([]);
  expect(ui.toasts.at(-1)?.text).toMatch(/original disk/);
  expect(calls("history_record")).toEqual([]);
  expect(calls("save_resume")).toEqual([]);
  expect(calls("mpv_set_property").some((args) => args.name === "pause")).toBe(false);
  await player.openPath(A);
  await inside.onFileLoaded();
  expect(seeks()).toEqual([]);
});

it.each(["load", "after load"])("keeps the queue on an ordinary error during %s", async (phase) => {
  const invoke = mocks.invoke.getMockImplementation()!;
  const write = vi.spyOn(player as unknown as { writeProp(name: string): Promise<boolean> }, "writeProp");
  const original = write.getMockImplementation()!;
  mocks.invoke.mockImplementation(async (name, args) => {
    if (name === "mpv_load" && phase === "load") throw "volume_refused";
    return invoke(name, args);
  });
  if (phase === "after load") {
    write.mockImplementation(async (name, ...args) => {
      if (name === "pause") throw "volume_refused";
      return original.call(player, name, ...args);
    });
  }
  try {
    expect(await player.openAt(A, 70, "one")).toBe(false);
    await settle();
    expect(calls("mpv_load")).toMatchObject([{ path: A, expectedVolume: "one" }]);
    expect(player.queue.map((item) => item.path)).toEqual([A, B]);
    expect(queueStore.state.entries).toHaveLength(2);
    expect(saved.map((row) => row.source)).toEqual([A, B]);
    expect(calls("close_file")).toEqual([]);
  } finally {
    write.mockRestore();
  }
});

it("ignores a refusal delivered after another start", async () => {
  const load = hold("mpv_load");
  const old = player.openAt(A, 70, "one");
  await load.pending;
  disk = "two";
  await player.openPath(MINE);
  load.release();
  expect(await old).toBe(false);
  await settle();
  expect(player.path).toBe(MINE);
  expect(player.queue.map((item) => item.path)).toEqual([MINE]);
  expect(saved.map((row) => row.source)).toEqual([MINE]);
  expect(calls("close_file")).toEqual([]);
});

it("a delayed close after refusal cannot stop the next start", async () => {
  let playing: unknown = null;
  const invoke = mocks.invoke.getMockImplementation()!;
  mocks.invoke.mockImplementation(async (name, args) => {
    const result = await invoke(name, args);
    if (name === "close_file") playing = null;
    if (name === "mpv_load" && result === null) playing = (args as Args).path;
    return result;
  });
  await player.openPath(MINE);
  const close = hold("close_file");
  const flush = hold("flush_resume");
  const opening = player.openAt(A, 70, "one");
  await flush.pending;
  disk = "two";
  flush.release();
  expect(await opening).toBe(false);
  await player.openPath(MINE);
  expect(playing).toBe(MINE);
  close.release();
  await settle();
  expect(playing).toBe(MINE);
  expect(calls("close_file")).toEqual([]);
});

it.each(["refusal", "Home", "success"])("holds the saved queue through disk naming until %s", async (outcome) => {
  await player.openPath(MINE);
  await settle();
  const previous = saved;
  expect(previous.map((row) => row.source)).toEqual([MINE]);
  mocks.invoke.mockClear();
  const load = hold("mpv_load");
  const opening = player.openAt(A, 70, "one");
  await load.pending;
  await settle();
  expect(kinds()).toEqual(["disk:one", "disk:one"]);
  const premature = calls("queue_set").length;
  if (outcome === "Home") await player.goHome();
  if (outcome === "refusal") disk = "two";
  load.release();
  expect(await opening).toBe(outcome === "success");
  await settle();
  expect.soft(premature).toBe(0);
  if (outcome === "success") {
    expect(calls("queue_set")).toHaveLength(1);
    expect(saved.map((row) => row.kind)).toEqual(["disk:one", "disk:one"]);
    return;
  }
  expect.soft(calls("queue_set")).toEqual([]);
  expect.soft(saved).toBe(previous);
  expect(player.queue).toEqual([]);
  await queueStore.load();
  expect(queueStore.state.entries.map((row) => row.source)).toEqual([MINE]);
  expect(calls("queue_set")).toEqual([]);
  await player.openPath(A);
  await inside.onFileLoaded();
  expect(seeks()).toEqual([]);
});

it.each([true, false])("respects a newer queue edit when refused=%s", async (refused) => {
  const load = hold("mpv_load");
  const opening = player.openAt(A, 70, "one");
  await load.pending;
  await settle();
  await queueStore.reorder(1, 0);
  await settle();
  expect(saved.map((row) => row.source)).toEqual([B, A]);
  const edited = saved;
  mocks.invoke.mockClear();
  if (refused) disk = "two";
  load.release();
  expect(await opening).toBe(!refused);
  await settle();
  expect(saved).toBe(edited);
  expect(calls("queue_set")).toEqual([]);
  expect(player.queue.map((row) => row.path)).toEqual([B, A]);
  expect(queueStore.state.entries.map((row) => row.source)).toEqual([B, A]);
});
