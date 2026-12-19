import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

import { QueueStore, type QueueStoreEntry } from "./queueStore";

function entry(uid: number, source: string, title: string, kind?: "yt"): QueueStoreEntry {
  return { id: uid, uid, source, title, position: uid, kind };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

beforeEach(() => {
  mocks.invoke.mockReset();
});

describe("queue store synchronization", () => {
  it("ignores a late SQLite response that would undo a newer edit", async () => {
    const store = new QueueStore();
    const replaced: string[][] = [];
    store.attach({
      replace: (entries) => replaced.push(entries.map((item) => item.source)),
      play: async () => undefined,
    });
    store.state = {
      entries: [entry(1, "a", "A"), entry(2, "b", "B"), entry(3, "c", "C")],
      currentIndex: 0,
      loading: false,
      error: null,
    };
    const get = deferred<unknown>();
    mocks.invoke.mockImplementation(async (command: string, args?: unknown) => {
      if (command === "queue_get") return await get.promise;
      if (command === "queue_set") return (args as { items: unknown[] }).items;
      return null;
    });

    const loading = store.load();
    await vi.waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("queue_get"));
    await store.reorder(2, 1); // C before B while the stale read is still pending.
    expect(store.state.entries.map((item) => item.source)).toEqual(["a", "c", "b"]);

    get.resolve([
      { id: 1, source: "a", title: "A", position: 0 },
      { id: 2, source: "b", title: "B", position: 1 },
      { id: 3, source: "c", title: "C", position: 2 },
    ]);
    await loading;
    expect(store.state.entries.map((item) => item.source)).toEqual(["a", "c", "b"]);
    expect(replaced.at(-1)).toEqual(["a", "c", "b"]);
    expect(store.state.loading).toBe(false);
  });

  it("serializes rapid edits so an older write cannot replace the newer order", async () => {
    const store = new QueueStore();
    store.state = {
      entries: [entry(1, "a", "A"), entry(2, "b", "B"), entry(3, "c", "C")],
      currentIndex: 0,
      loading: false,
      error: null,
    };
    const writes: { items: { source: string; title: string }[]; answer: ReturnType<typeof deferred<unknown>> }[] = [];
    mocks.invoke.mockImplementation((command: string, args?: unknown) => {
      if (command === "queue_set") {
        const answer = deferred<unknown>();
        writes.push({ items: (args as { items: { source: string; title: string }[] }).items, answer });
        return answer.promise;
      }
      return Promise.resolve(null);
    });

    const first = store.reorder(2, 0);
    const second = store.reorder(1, 2);
    expect(store.state.entries.map((item) => item.source)).toEqual(["c", "b", "a"]);
    await vi.waitFor(() => expect(writes.length).toBe(1));
    expect(writes[0].items.map((item) => item.source)).toEqual(["c", "a", "b"]);

    // The first (now stale) response answers while the second edit is pending.
    writes[0].answer.resolve([{ id: 1, source: "a", title: "A", position: 0 }]);
    await vi.waitFor(() => expect(writes.length).toBe(2));
    expect(store.state.entries.map((item) => item.source)).toEqual(["c", "b", "a"]);
    expect(writes[1].items.map((item) => item.source)).toEqual(["c", "b", "a"]);
    writes[1].answer.resolve([]);
    await Promise.all([first, second]);
    expect(store.state.entries.map((item) => item.source)).toEqual(["c", "b", "a"]);
    expect(store.state.error).toBeNull();
  });

  it("ignores a late write from an old queue after Home or a new queue boundary", async () => {
    const store = new QueueStore();
    store.state = {
      entries: [entry(1, "a", "A"), entry(2, "b", "B"), entry(3, "c", "C")],
      currentIndex: 0,
      loading: false,
      error: null,
    };
    const first = deferred<unknown>();
    let calls = 0;
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "queue_set") {
        calls += 1;
        if (calls === 1) return await first.promise;
        throw new Error("disk full");
      }
      return null;
    });
    const oldEdit = store.reorder(2, 1);
    await vi.waitFor(() => expect(calls).toBe(1));
    // A new media opening replaces the queue while the old write is pending.
    store.replaceFromPlayback(
      [
        { path: "x", name: "X", duration: null },
        { path: "y", name: "Y", duration: null },
      ],
      0,
      false,
    );
    first.resolve([]);
    await oldEdit;
    expect(store.state.entries.map((item) => item.source)).toEqual(["x", "y"]);

    // The new queue's baseline is still X/Y when its own write fails.
    await store.reorder(1, 0);
    expect(store.state.entries.map((item) => item.source)).toEqual(["x", "y"]);
    expect(store.state.error).toContain("disk full");
  });

  it("reconciles the playback adapter on a failed write and preserves kinds on playlist load", async () => {
    const store = new QueueStore();
    const replaced: { sources: string[]; index: number; kinds: (string | undefined)[] }[] = [];
    store.attach({
      replace: (entries, index) => replaced.push({
        sources: entries.map((item) => item.source),
        index,
        kinds: entries.map((item) => item.kind),
      }),
      play: async () => undefined,
    });
    const rows = [
      { id: 1, source: "a", title: "A", position: 0 },
      { id: 2, source: "b", title: "B", position: 1 },
      { id: 3, source: "c", title: "C", position: 2 },
    ];
    store.state = { entries: rows.map((row) => entry(row.id, row.source, row.title)), currentIndex: 0, loading: false, error: null };
    // No persistChain work, so the read reaches storage at once.
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "queue_get") return rows;
      if (command === "queue_set") throw new Error("db locked");
      return null;
    });
    await store.reorder(1, 2);
    expect(store.state.error).toContain("db locked");
    expect(store.state.entries.map((item) => item.source)).toEqual(["a", "b", "c"]);
    expect(store.state.currentIndex).toBe(0);
    expect(replaced.at(-1)).toMatchObject({ sources: ["a", "b", "c"], index: 0 });

    // A loaded playlist preserves the playback kind of matching entries and updates both views.
    store.state = {
      entries: [entry(10, "C:\\y", "Old Y", "yt"), entry(11, "C:\\a", "Old A")],
      currentIndex: 0,
      loading: false,
      error: null,
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "queue_load") {
        return {
          count: 2,
          entries: [
            { id: 20, source: "C:\\a", title: "A", position: 0 },
            { id: 21, source: "C:\\y", title: "Y", position: 1 },
          ],
        };
      }
      return null;
    });
    expect(await store.loadPlaylist("list.m3u", true)).toBe(2);
    expect(store.state.entries.map((item) => item.source)).toEqual(["C:\\a", "C:\\y"]);
    expect(store.state.entries[1].kind).toBe("yt");
    expect(store.state.currentIndex).toBe(1);
    expect(replaced.at(-1)).toMatchObject({ sources: ["C:\\a", "C:\\y"], index: 1 });
    expect(replaced.at(-1)?.kinds).toEqual([undefined, "yt"]);
  });
});
