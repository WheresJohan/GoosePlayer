import { beforeEach, describe, expect, it, vi } from "vitest";

// Mock the Tauri invoke layer so tests run without a backend.
const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args) }));

import {
  historyApi,
  queueApi,
  type HistoryEntry,
  type QueueEntry,
} from "./history";
import { naturalCompare, QueueStore, reorder } from "./queueStore";

function entry(id: number, source: string, title: string, position = 0): QueueEntry {
  return { id, source, title, position };
}

function history(id: number, title: string, position: number, duration: number): HistoryEntry {
  return {
    id,
    source: `file${id}`,
    title,
    kind: "file",
    position,
    duration,
    updated: id,
  };
}

beforeEach(() => {
  invoke.mockReset();
});

describe("history API wrappers", () => {
  it("records an item and lists recent/in-progress", async () => {
    const record = { source: "a.mkv", title: "A", kind: "file", position: 10, duration: 100 };
    invoke.mockResolvedValueOnce({ id: 1, ...record, updated: 1 });
    await historyApi.record(record);
    expect(invoke).toHaveBeenCalledWith("history_record", { record });

    invoke.mockResolvedValueOnce([history(1, "A", 10, 100)]);
    const recent = await historyApi.recent(10);
    expect(invoke).toHaveBeenCalledWith("history_recent", { limit: 10 });
    expect(recent[0].title).toBe("A");

    invoke.mockResolvedValueOnce([history(1, "A", 10, 100)]);
    const progressing = await historyApi.inProgress(5);
    expect(invoke).toHaveBeenCalledWith("history_in_progress", { limit: 5 });
    expect(progressing).toHaveLength(1);
  });

  it("searches and clears history", async () => {
    invoke.mockResolvedValueOnce([]);
    await historyApi.search("query", 20);
    expect(invoke).toHaveBeenCalledWith("history_search", { query: "query", limit: 20 });

    invoke.mockResolvedValueOnce(undefined);
    await historyApi.clear();
    expect(invoke).toHaveBeenCalledWith("history_clear");

    invoke.mockResolvedValueOnce(undefined);
    await historyApi.clearOne("a.mkv");
    expect(invoke).toHaveBeenCalledWith("history_clear_one", { source: "a.mkv" });

    invoke.mockResolvedValueOnce(2);
    expect(await historyApi.clearInProgress()).toBe(2);
    expect(invoke).toHaveBeenCalledWith("history_clear_in_progress");
  });

  it("reads a resume position only when enabled", async () => {
    invoke.mockResolvedValueOnce(42);
    expect(await historyApi.resume("a.mkv", true)).toBe(42);
    expect(invoke).toHaveBeenCalledWith("history_resume", { source: "a.mkv", enabled: true });
  });
});

describe("queue store", () => {
  it("reorders without mutating the source array", () => {
    const items = [entry(1, "a", "A"), entry(2, "b", "B"), entry(3, "c", "C")];
    const next = reorder(items, 2, 0);
    expect(next.map((e) => e.source)).toEqual(["c", "a", "b"]);
    expect(items.map((e) => e.source)).toEqual(["a", "b", "c"]);
  });

  it("ignores out-of-range reorder", () => {
    const items = [entry(1, "a", "A"), entry(2, "b", "B")];
    expect(reorder(items, 0, 5)).toEqual(items);
    expect(reorder(items, -1, 0)).toEqual(items);
  });

  it("natural sort puts episode 2 before episode 10", () => {
    const names = ["Episode 10", "Episode 2", "Episode 1"];
    expect(names.sort(naturalCompare)).toEqual(["Episode 1", "Episode 2", "Episode 10"]);
  });

  it("natural sort ignores case for both the numeric and alphabetical parts", () => {
    // The non-numeric runs are compared with toLowerCase().localeCompare(),
    // so "Episode " and "episode " are equal and the numbers decide (2 before
    // 10). A case-sensitive compare would put all lowercase names first and
    // break that numeric order. "ALPHA"/"beta" checks the alphabetical branch.
    const episodes = ["episode 10", "Episode 2", "EPISODE 1"];
    expect(episodes.sort(naturalCompare)).toEqual(["EPISODE 1", "Episode 2", "episode 10"]);

    const mixed = ["beta", "ALPHA", "Beta", "alpha"];
    expect(mixed.sort(naturalCompare)).toEqual(["ALPHA", "alpha", "beta", "Beta"]);
  });

  it("persists a reorder and updates positions", async () => {
    const before = [entry(1, "a", "A", 0), entry(2, "b", "B", 1), entry(3, "c", "C", 2)];
    const store = new QueueStore();
    store.state = { entries: before, currentIndex: -1, loading: false, error: null };

    const saved = [
      entry(3, "c", "C", 0),
      entry(1, "a", "A", 1),
      entry(2, "b", "B", 2),
    ];
    invoke.mockResolvedValueOnce(saved);

    await store.reorder(2, 0);

    expect(invoke).toHaveBeenCalledWith("queue_set", {
      items: [
        { source: "c", title: "C" },
        { source: "a", title: "A" },
        { source: "b", title: "B" },
      ],
    });
    expect(store.state.entries.map((e) => e.source)).toEqual(["c", "a", "b"]);
    expect(store.state.entries.map((e) => e.position)).toEqual([0, 1, 2]);
  });

  it("rolls back a failed reorder", async () => {
    const before = [entry(1, "a", "A", 0), entry(2, "b", "B", 1)];
    const store = new QueueStore();
    store.state = { entries: before, currentIndex: -1, loading: false, error: null };
    invoke.mockRejectedValueOnce(new Error("db locked"));

    await store.reorder(0, 1);

    expect(store.state.entries.map((e) => e.source)).toEqual(["a", "b"]);
    expect(store.state.error).toContain("db locked");
  });

  it("exports the captured current queue only after persisting it", async () => {
    const store = new QueueStore();
    invoke.mockResolvedValueOnce([entry(1, "new", "New", 0)]);
    invoke.mockResolvedValueOnce({ path: "queue.m3u8", count: 1 });

    await expect(store.setAndSave([{ source: "new", title: "New" }], "queue.m3u8")).resolves.toBe(1);

    expect(invoke.mock.calls.map(([command]) => command)).toEqual(["queue_set", "queue_save"]);
    expect(invoke).toHaveBeenCalledWith("queue_set", { items: [{ source: "new", title: "New" }] });
  });

  it("aborts the export when persisting the current queue fails, so stale entries are not exported", async () => {
    const store = new QueueStore();
    const stale = [entry(1, "stale", "Stale", 0)];
    store.state = { entries: stale, currentIndex: -1, loading: false, error: null };
    invoke.mockRejectedValueOnce(new Error("db locked"));

    await expect(
      store.setAndSave([{ source: "current", title: "Current" }], "queue.m3u8"),
    ).rejects.toThrow("db locked");

    // queue_save was never reached: the stale persisted entries stay unsaved
    // as "current", and the failure is surfaced instead of swallowed.
    expect(invoke).not.toHaveBeenCalledWith("queue_save", expect.anything());
    expect(store.state.entries.map((e) => e.source)).toEqual(["stale"]);
    expect(store.state.error).toContain("db locked");
  });

  it("saves and loads a playlist", async () => {
    const store = new QueueStore();
    invoke.mockResolvedValueOnce({ path: "queue.m3u8", count: 3 });
    expect(await store.save("queue.m3u8")).toBe(3);
    expect(invoke).toHaveBeenCalledWith("queue_save", { path: "queue.m3u8" });

    invoke.mockResolvedValueOnce({
      entries: [entry(1, "a", "A", 0)],
      count: 1,
    });
    expect(await store.loadPlaylist("list.m3u", true)).toBe(1);
    expect(invoke).toHaveBeenCalledWith("queue_load", { path: "list.m3u", natural: true });
    expect(store.state.entries).toHaveLength(1);
  });

  it("queue API calls use the right command names", async () => {
    invoke.mockResolvedValueOnce([]);
    await queueApi.get();
    expect(invoke).toHaveBeenCalledWith("queue_get");

    invoke.mockResolvedValueOnce([entry(1, "a", "A", 0)]);
    await queueApi.set([{ source: "a", title: "A" }]);
    expect(invoke).toHaveBeenCalledWith("queue_set", {
      items: [{ source: "a", title: "A" }],
    });
  });
});
