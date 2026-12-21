import { describe, expect, it } from "vitest";
import {
  enqueueIndex,
  insertQueueItem,
  isYouTubeWatchUrl,
  moveQueueItem,
  moveToPlayNext,
  removeQueueItem,
  upNextIndexes,
  youtubeVideoId,
  type QueueEntryLike,
} from "./queue";

const item = (name: string, extra: Partial<QueueEntryLike> = {}): QueueEntryLike => ({
  name,
  path: name,
  ...extra,
});

describe("YouTube-style queue edits", () => {
  it("adds at the end, or right after the current video for play-next", () => {
    const items = [item("a"), item("b"), item("c")];
    expect(insertQueueItem(items, item("d"), 0).items.map((i) => i.name)).toEqual(["a", "b", "c", "d"]);
    const next = insertQueueItem(items, item("d"), 0, true);
    expect(next.items.map((i) => i.name)).toEqual(["a", "d", "b", "c"]);
    expect(next.index).toBe(1);
    expect(enqueueIndex(0, -1, true)).toBe(0);
  });

  it("keeps one copy of a video, whatever its link decoration", () => {
    const items = [item("Watch", { path: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", kind: "yt" })];
    const again = insertQueueItem(
      items,
      item("Watch again", {
        path: "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s&list=PLx",
        kind: "yt",
      }),
      0,
    );
    expect(again.added).toBe(false);
    expect(again.items).toHaveLength(1);
  });

  it("recognises watch, Shorts, live and short links, not channel pages", () => {
    expect(youtubeVideoId("https://www.youtube.com/watch?v=dQw4w9WgXcQ")).toBe("dQw4w9WgXcQ");
    expect(youtubeVideoId("https://youtu.be/dQw4w9WgXcQ?si=x")).toBe("dQw4w9WgXcQ");
    expect(isYouTubeWatchUrl("https://www.youtube.com/shorts/dQw4w9WgXcQ")).toBe(true);
    expect(isYouTubeWatchUrl("https://www.youtube.com/@channel")).toBe(false);
    expect(isYouTubeWatchUrl("C:\\videos\\a.mp4")).toBe(false);
  });

  it("removing an earlier video keeps the current one current", () => {
    const items = [item("a"), item("b"), item("c"), item("d")];
    const removed = removeQueueItem(items, 0, 2);
    expect(removed.items.map((i) => i.name)).toEqual(["b", "c", "d"]);
    expect(removed.index).toBe(1);
    // Removing the current one leaves the next video in its place.
    expect(removeQueueItem(items, 2, 2).index).toBe(2);
    // Removing the last one clamps to the new end.
    expect(removeQueueItem(items, 3, 3).index).toBe(2);
  });

  it("moving a video keeps the current one current", () => {
    const items = [item("a"), item("b"), item("c"), item("d")];
    const movedCurrent = moveQueueItem(items, 1, 3, 1);
    expect(movedCurrent.items.map((i) => i.name)).toEqual(["a", "c", "d", "b"]);
    expect(movedCurrent.index).toBe(3);
    const movedAcross = moveQueueItem(items, 3, 0, 1);
    expect(movedAcross.index).toBe(2);
    const movedAfter = moveQueueItem(items, 0, 2, 1);
    expect(movedAfter.index).toBe(0);
    expect(moveQueueItem(items, 0, 9, 1).items.map((i) => i.name)).toEqual(["a", "b", "c", "d"]);
  });

  it("moving an earlier video to play next lands right after an interior current video", () => {
    const items = [item("a"), item("b"), item("c"), item("d"), item("e")];
    // Current is "c" (index 2); removing "a" shifts it to index 1.
    const moved = moveToPlayNext(items, 0, 2);
    expect(moved.items.map((i) => i.name)).toEqual(["b", "c", "a", "d", "e"]);
    expect(moved.index).toBe(1);
    expect(moved.items[moved.index + 1]?.name).toBe("a");
  });

  it("moving an earlier video to play next works when the current video is last", () => {
    const items = [item("a"), item("b"), item("c"), item("d")];
    // Current is "d" (index 3, last); the pre-removal destination 4 would be
    // out of range, the post-removal one (3) appends right after "d".
    const moved = moveToPlayNext(items, 0, 3);
    expect(moved.items.map((i) => i.name)).toEqual(["b", "c", "d", "a"]);
    expect(moved.index).toBe(2);
    const movedSecond = moveToPlayNext(items, 1, 3);
    expect(movedSecond.items.map((i) => i.name)).toEqual(["a", "c", "d", "b"]);
    expect(movedSecond.index).toBe(2);
  });

  it("moving a later video to play next still lands right after the current one", () => {
    const items = [item("a"), item("b"), item("c"), item("d")];
    const moved = moveToPlayNext(items, 3, 1);
    expect(moved.items.map((i) => i.name)).toEqual(["a", "b", "d", "c"]);
    expect(moved.index).toBe(1);
    // The current video itself, and bad indexes, do not move.
    expect(moveToPlayNext(items, 1, 1).items.map((i) => i.name)).toEqual(["a", "b", "c", "d"]);
    expect(moveToPlayNext(items, 9, 1).items.map((i) => i.name)).toEqual(["a", "b", "c", "d"]);
  });

  it("lists up-next in play order, wrapping once with repeat all", () => {
    expect(upNextIndexes(4, 1, "off")).toEqual([2, 3]);
    expect(upNextIndexes(4, 3, "off")).toEqual([]);
    expect(upNextIndexes(4, 3, "all")).toEqual([0, 1, 2]);
    expect(upNextIndexes(0, -1, "all")).toEqual([]);
  });
});
