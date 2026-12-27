import { beforeEach, describe, expect, it, vi } from "vitest";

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

import { libraryMenu, queueMenu } from "./itemMenus";
import { player } from "./player.svelte";
import { queueStore } from "./queueStore";
import { ui } from "./state.svelte";

const A = "V:\\A.mkv";
const B = "V:\\B.mkv";
const MINE = "C:\\Mine.mkv";
const item = (path: string, kind?: "library") => ({ path, name: path, duration: null, kind });

/** Another disk is at V: now. */
let swapped = false;
/** What SQLite holds for the queue. */
let saved: { source: string; kind?: string }[] = [];
/** Holds the answer about the disk back until the test lets it go. */
let hold: Promise<void> | null = null;

const asked = () => mocks.invoke.mock.calls.filter(([name]) => name === "library_offline_sources");
const loaded = () =>
  mocks.invoke.mock.calls
    .filter(([name]) => name === "mpv_load")
    .map(([, args]) => (args as { path: string }).path);

const fromLibrary = (path: string) => {
  player.libraryOpen = path;
  return player.openPaths([path]);
};
const menu = (path: string, label: string) =>
  libraryMenu({ path, title: path }, () => undefined, () => undefined)
    .flat()
    .find((entry) => entry.label === label)!
    .run!();
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  swapped = false;
  saved = [];
  hold = null;
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (name, args) => {
    const path = (args as { path?: string } | undefined)?.path ?? "";
    if (name === "library_offline_sources") {
      await hold;
      return swapped && path.startsWith("V:") ? ["V:\\"] : [];
    }
    if (name === "plan_open") {
      const queue = path === MINE ? [item(MINE)] : [item(A), item(B)];
      return { kind: "video", queue, index: queue.findIndex((entry) => entry.path === path), folder: "V:\\" };
    }
    if (name === "queue_set") saved = (args as { items: typeof saved }).items;
    if (name === "queue_get") {
      return saved.map((row, id) => ({ id, title: row.source, position: id, kind: "", ...row }));
    }
    return null;
  });
  ui.toasts = [];
  player.settings.openInNewWindow = false;
  player.queue = [item(MINE)];
  player.queueIndex = 0;
  player.path = MINE;
  player.hasFile = true;
  queueStore.replaceFromPlayback(player.queue, 0, false);
});

describe("a Library file while another disk has its drive letter", () => {
  it("does not start, leaves the queue and the playing file alone, and says how to reconnect", async () => {
    swapped = true;
    expect(await fromLibrary(A)).toBe(false);
    expect(loaded()).toEqual([]);
    expect(player.path).toBe(MINE);
    expect(player.queue.map((entry) => entry.path)).toEqual([MINE]);
    expect(ui.toasts.at(-1)?.text).toMatch(/V:\\.*another disk.*Connect the original disk/);
    expect(mocks.invoke.mock.calls.map(([name]) => name)).not.toContain("history_record");

    swapped = false;
    expect(await fromLibrary(A)).toBe(true);
    expect(loaded()).toEqual([A]);
  });

  it("is not queued from the menu, and is again once the disk is back", async () => {
    swapped = true;
    menu(A, "Play next");
    menu(A, "Add to queue");
    await settle();
    expect(player.queue.map((entry) => entry.path)).toEqual([MINE]);
    swapped = false;
    menu(A, "Add to queue");
    await settle();
    expect(player.queue.map((entry) => entry.path)).toEqual([MINE, A]);
  });

  it("is asked about again when it starts from the queue", async () => {
    menu(A, "Add to queue");
    await settle();
    // A queue edit rebuilds the list from the store.
    await queueStore.reorder(1, 0);
    swapped = true;
    queueMenu(player.queue[0], 0, (at) => void player.playQueueIndex(at))[0][0].run!();
    await settle();
    expect(loaded()).toEqual([]);
    expect([player.path, player.queueIndex, queueStore.state.currentIndex]).toEqual([MINE, 1, 1]);
    swapped = false;
    await player.playQueueIndex(0);
    expect(loaded()).toEqual([A]);
  });

  it("covers the folder's other files that were queued along with it", async () => {
    await fromLibrary(A);
    swapped = true;
    await player.nextFile();
    expect(loaded()).toEqual([A]);
    expect(player.path).toBe(A);
  });

  it("is still known as a Library file in the saved queue after a restart", async () => {
    menu(A, "Add to queue");
    await settle();
    expect(saved.map((row) => row.kind)).toEqual([undefined, "library"]);
    queueStore.clearPlayback();
    await queueStore.load();
    swapped = true;
    await player.playQueueIndex(1);
    expect(loaded()).toEqual([]);
  });

  it("does not take over from a file started while the disk was being asked", async () => {
    let release = () => undefined as void;
    hold = new Promise((resolve) => (release = resolve));
    player.queue = [item(MINE), item(A, "library")];
    const late = player.playQueueIndex(1);
    await player.playQueueIndex(0);
    release();
    await late;
    expect(loaded()).toEqual([MINE]);
  });

  it("falls back to the next playable file, or the start screen, after an engine error", async () => {
    const fail = () => (player as unknown as { onPlaybackError(): void }).onPlaybackError();
    swapped = true;
    player.queue = [item(MINE), item(A, "library"), item(B)];
    fail();
    await settle();
    expect(loaded()).toEqual([B]);

    player.queue = [item(MINE), item(A, "library")];
    player.queueIndex = 0;
    player.path = MINE;
    fail();
    await settle();
    expect(loaded()).toEqual([B]);
    expect(player.hasFile).toBe(false);
  });

  it("does not start when the check itself fails", async () => {
    mocks.invoke.mockImplementation(async (name) => {
      if (name === "library_offline_sources") throw "The folders could not be checked: x";
      return null;
    });
    expect(await fromLibrary(A)).toBe(false);
    expect(ui.toasts.at(-1)?.text).toContain("could not be checked");
  });
});

describe("a file opened outside the Library", () => {
  it("plays from the disk that is there now, and nothing is asked", async () => {
    swapped = true;
    expect(await player.openPaths([A])).toBe(true);
    await player.nextFile();
    expect(loaded()).toEqual([A, B]);
    expect(asked()).toEqual([]);
  });
});
