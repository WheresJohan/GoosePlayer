import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => undefined }) }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({}) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import { player } from "./player.svelte";
import { ui } from "./state.svelte";

const engine = () =>
  mocks.invoke.mock.calls
    .filter(([command]) => command === "mpv_set_property" || command === "mpv_command")
    .map(([, args]) => {
      const { name, value, args: rest } = args as { name: string; value?: string; args?: unknown[] };
      return `${name} ${value ?? rest?.join(" ")}`;
    });

const at = (position: number) =>
  (player as unknown as { updateChapterSkip(p: number): void }).updateChapterSkip(position);

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.invoke.mockResolvedValue(null);
  ui.toasts = [];
  player.chapters = [
    { time: 0, title: "Cold open" },
    { time: 45, title: "Recap" },
    { time: 75, title: "Part A" },
    { time: 600, title: "Credits" },
  ];
  player.duration = 700;
  player.settings.skipIntro = false;
  player.settings.skipRecap = false;
  player.settings.skipCredits = false;
  player.chapterSkip = null;
  player.queue = [];
  player.queueIndex = -1;
  player.youtubeOpen = false;
  player.youtubeUrl = "";
  player.youtubeTitle = "";
  const privates = player as unknown as {
    skippedChapter: number;
    manualChapterSeek: number;
    announcedSkips: Set<number>;
    dismissedAutoSkips: Set<number>;
    queueHydrated: boolean;
    queueHydration: unknown;
    queueSnapshotPending: boolean;
  };
  privates.skippedChapter = -1;
  privates.manualChapterSeek = -1;
  privates.announcedSkips.clear();
  privates.dismissedAutoSkips.clear();
  privates.queueHydrated = false;
  privates.queueHydration = null;
  privates.queueSnapshotPending = false;
});

describe("early skip offers", () => {
  it("offers the recap ten seconds before it starts, and jumps to its end", async () => {
    at(34);
    expect(player.chapterSkip).toBeNull();
    at(35);
    expect(player.chapterSkip).toMatchObject({ index: 1, kind: "recap", upcoming: true, auto: false });
    await player.skipChapter();
    expect(engine()).toContain("seek 75 absolute+exact");
  });

  it("announces an automatic skip early, once, and honours Play it", () => {
    player.settings.skipRecap = true;
    at(36);
    at(37);
    at(38);
    const announcements = ui.toasts.filter((toast) => toast.text.startsWith("Skipping recap"));
    expect(announcements).toHaveLength(1);
    expect(announcements[0].text).toBe("Skipping recap in 9 s");
    announcements[0].action?.run();
    mocks.invoke.mockClear();
    at(45.1);
    expect(engine()).not.toContain("seek 75 absolute+exact");
    expect(player.chapterSkip).toMatchObject({ kind: "recap", auto: false });
  });

  it("still auto-skips at the chapter start when nobody objects", async () => {
    player.settings.skipCredits = true;
    at(590);
    expect(player.chapterSkip).toMatchObject({ index: 3, kind: "credits", upcoming: true });
    expect(ui.toasts.some((toast) => toast.text.startsWith("Skipping credits"))).toBe(true);
    mocks.invoke.mockClear();
    at(600.1);
    // The jump is kicked off from the watcher; let its seek land.
    await Promise.resolve();
    expect(engine()).toContain("seek 700 absolute+exact");
  });

  it("offers nothing for credits when the file end is not known", () => {
    player.duration = 0;
    at(595);
    expect(player.chapterSkip).toBeNull();
  });
});

describe("queueing", () => {
  const queueItem = (name: string, path = name) => ({ path, name, duration: null });

  it("adds without disturbing playback, and plays next on request", () => {
    player.queue = [queueItem("a"), queueItem("b")];
    player.queueIndex = 0;
    expect(player.enqueueItem(queueItem("c"))).toBe(true);
    expect(player.queue.map((i) => i.name)).toEqual(["a", "b", "c"]);
    player.playNextQueueIndex(2);
    expect(player.queue.map((i) => i.name)).toEqual(["a", "c", "b"]);
    expect(player.queueIndex).toBe(0);
  });

  it("plays an earlier row next when the current video is an interior item", () => {
    player.queue = [queueItem("a"), queueItem("b"), queueItem("c"), queueItem("d"), queueItem("e")];
    player.queueIndex = 2;
    player.playNextQueueIndex(0);
    expect(player.queue.map((i) => i.name)).toEqual(["b", "c", "a", "d", "e"]);
    expect(player.queueIndex).toBe(1);
  });

  it("plays an earlier row next when the current video is the last item", () => {
    player.queue = [queueItem("a"), queueItem("b"), queueItem("c"), queueItem("d")];
    player.queueIndex = 3;
    player.playNextQueueIndex(0);
    expect(player.queue.map((i) => i.name)).toEqual(["b", "c", "d", "a"]);
    expect(player.queueIndex).toBe(2);
  });

  it("refuses a second copy of the same video", () => {
    player.queue = [queueItem("a")];
    player.queueIndex = 0;
    expect(player.enqueueItem(queueItem("a copy", "a"))).toBe(false);
    expect(player.queue).toHaveLength(1);
    expect(ui.toasts.at(-1)?.text).toBe("Already in the queue.");
  });

  it("queues the YouTube video open in the view, and says so when there is none", () => {
    player.queue = [queueItem("a")];
    player.queueIndex = 0;
    player.youtubeOpen = true;
    player.youtubeUrl = "https://www.youtube.com/@channel";
    player.youtubeTitle = "Channel";
    expect(player.queueCurrentYouTube()).toBe(false);
    player.youtubeUrl = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    player.youtubeTitle = "A video";
    expect(player.queueCurrentYouTube()).toBe(true);
    expect(player.queue.at(-1)).toMatchObject({ name: "A video", kind: "yt" });
  });

  it("keeps the playing video current through remove, move and clear", () => {
    player.queue = [queueItem("a"), queueItem("b"), queueItem("c")];
    player.queueIndex = 1;
    player.removeQueueIndex(0);
    expect(player.queue.map((i) => i.name)).toEqual(["b", "c"]);
    expect(player.queueIndex).toBe(0);
    player.moveQueueIndex(1, 0);
    expect(player.queue.map((i) => i.name)).toEqual(["c", "b"]);
    expect(player.queueIndex).toBe(1);
    player.clearQueue();
    expect(player.queue.map((i) => i.name)).toEqual(["b"]);
    expect(player.queueIndex).toBe(0);
  });
});

describe("queue hydration on relaunch", () => {
  const saved = [
    { id: 1, source: "a.mkv", title: "A", position: 0 },
    { id: 2, source: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "Video", position: 1 },
    { id: 3, source: "https://example.com/c.mp4", title: "", position: 2 },
  ];

  const commands = () => mocks.invoke.mock.calls.map(([command]) => command);

  function fakeStore() {
    mocks.invoke.mockImplementation(async (command: string, args?: unknown) => {
      if (command === "queue_get") return saved;
      if (command === "queue_set") {
        const items = (args as { items: { source: string; title: string }[] }).items;
        return items.map((item, index) => ({ id: index + 1, ...item, position: index }));
      }
      return null;
    });
  }

  it("restores the saved queue without writing a snapshot", async () => {
    fakeStore();
    player.queue = [];
    player.queueIndex = -1;

    await player.hydrateQueue();

    expect(player.queue.map((item) => item.path)).toEqual(saved.map((entry) => entry.source));
    expect(player.queue.map((item) => item.name)).toEqual([
      "A",
      "Video",
      "https://example.com/c.mp4",
    ]);
    expect(player.queueIndex).toBe(-1);
    expect(commands()).toEqual(["queue_get"]);
  });

  it("never lets the initial empty state overwrite the saved entries", async () => {
    fakeStore();
    player.queue = [];
    player.queueIndex = -1;

    // A snapshot attempt while still unhydrated and empty (e.g. clearing an
    // as-yet untouched queue) must not persist [] over the saved queue.
    player.clearQueue();
    await player.hydrateQueue();

    expect(player.queue.map((item) => item.path)).toEqual(saved.map((entry) => entry.source));
    expect(commands()).not.toContain("queue_set");
  });

  it("keeps an explicitly set queue over the saved one, writing it only after the read", async () => {
    fakeStore();
    player.queue = [{ path: "startup.mkv", name: "startup.mkv", duration: null }];
    player.queueIndex = 0;

    const snapshot = (player as unknown as { saveQueueSnapshot(): void }).saveQueueSnapshot;
    snapshot.call(player);
    await player.hydrateQueue();

    expect(player.queue.map((item) => item.path)).toEqual(["startup.mkv"]);
    expect(player.queueIndex).toBe(0);
    // Hydration read first, then the explicit queue was written.
    expect(commands()).toEqual(["queue_get", "queue_set"]);
    expect(mocks.invoke).toHaveBeenCalledWith("queue_set", {
      items: [{ source: "startup.mkv", title: "startup.mkv" }],
    });
  });
});
