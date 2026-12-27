import type { RepeatMode } from "./types";

export interface QueueState {
  items: { name: string; path?: string }[];
  index: number;
  repeat: RepeatMode;
}

/**
 * The file after this one. "repeat one" is handled by mpv itself, so the
 * automatic countdown ignores it; a manual Next still moves on.
 */
export function nextIndex(queue: QueueState, automatic = false): number | null {
  if (queue.items.length === 0) return null;
  if (automatic && queue.repeat === "one") return null;
  if (queue.index + 1 < queue.items.length) return queue.index + 1;
  if (queue.repeat === "all" && queue.items.length > 1) return 0;
  return null;
}

/**
 * The next entry after a failure that has not failed in this pass. Repeat
 * rules still apply: with repeat off a failure at the last entry ends the
 * pass; with repeat all it wraps, but every failed entry is skipped. Null
 * means no entry is left, so the player goes back to the start screen.
 */
export function nextUntriedIndex(queue: QueueState, failed: Set<string>): number | null {
  let index = queue.index;
  for (let step = 0; step < queue.items.length; step += 1) {
    const next = nextIndex({ ...queue, index }, false);
    if (next === null) return null;
    index = next;
    const item = queue.items[index];
    if (!failed.has(item.path ?? item.name)) return index;
    if (index === queue.index) return null;
  }
  return null;
}

export function prevIndex(queue: QueueState): number | null {
  if (queue.items.length === 0) return null;
  if (queue.index > 0) return queue.index - 1;
  if (queue.repeat === "all" && queue.items.length > 1) return queue.items.length - 1;
  return null;
}

export function hasNext(queue: QueueState, automatic = false): boolean {
  return nextIndex(queue, automatic) !== null;
}

export function nextName(queue: QueueState, automatic = true): string {
  const index = nextIndex(queue, automatic);
  return index === null ? "" : queue.items[index]?.name ?? "";
}

/**
 * Up-next queue edits, in the shape of YouTube's queue panel: add a video,
 * play it next, remove it, move it. Every edit reports the new current
 * index so the item that is playing stays the current one.
 */

export interface QueueEntryLike {
  name: string;
  path?: string;
  kind?: "yt" | "url" | "file" | "library" | `disk:${string}`;
}

/** The video id of a YouTube watch, Shorts, live or embed link, else null. */
export function youtubeVideoId(text: string): string | null {
  try {
    const url = new URL(text.trim());
    const host = url.hostname.toLowerCase();
    const id = /^[A-Za-z0-9_-]{6,20}$/;
    if (host === "youtu.be") {
      const first = url.pathname.split("/").filter(Boolean)[0] ?? "";
      return id.test(first) ? first : null;
    }
    if (host === "youtube.com" || host.endsWith(".youtube.com")) {
      const fromQuery = url.searchParams.get("v") ?? "";
      if (id.test(fromQuery)) return fromQuery;
      const parts = url.pathname.split("/").filter(Boolean);
      if ((parts[0] === "shorts" || parts[0] === "live" || parts[0] === "embed") && id.test(parts[1] ?? "")) {
        return parts[1];
      }
    }
  } catch {
    /* not a link */
  }
  return null;
}

export function isYouTubeWatchUrl(text: string): boolean {
  return youtubeVideoId(text) !== null;
}

/** The identity used to keep one copy of a video in the queue. */
export function queueItemKey(item: QueueEntryLike): string {
  const path = item.path ?? "";
  if (path) {
    const video = youtubeVideoId(path);
    if (video) return `yt:${video}`;
    return path;
  }
  return item.name;
}

/** Where an added video lands: right after the current one, or at the end. */
export function enqueueIndex(length: number, currentIndex: number, playNext: boolean): number {
  if (currentIndex < 0 || currentIndex >= length) return length;
  return playNext ? currentIndex + 1 : length;
}

export function insertQueueItem<T extends QueueEntryLike>(
  items: T[],
  item: T,
  currentIndex: number,
  playNext = false,
): { items: T[]; index: number; added: boolean } {
  const key = queueItemKey(item);
  if (items.some((existing) => queueItemKey(existing) === key)) {
    return { items, index: -1, added: false };
  }
  const index = enqueueIndex(items.length, currentIndex, playNext);
  const next = items.slice();
  next.splice(index, 0, item);
  return { items: next, index, added: true };
}

export function removeQueueItem<T>(
  items: T[],
  index: number,
  currentIndex: number,
): { items: T[]; index: number } {
  if (index < 0 || index >= items.length) return { items: items.slice(), index: currentIndex };
  const next = items.slice();
  next.splice(index, 1);
  let current = currentIndex;
  if (index < currentIndex) current = currentIndex - 1;
  // Removing the current item leaves the index on the next one, clamped.
  if (current > next.length - 1) current = next.length - 1;
  return { items: next, index: current };
}

export function moveQueueItem<T>(
  items: T[],
  from: number,
  to: number,
  currentIndex: number,
): { items: T[]; index: number } {
  if (from < 0 || from >= items.length || to < 0 || to >= items.length || from === to) {
    return { items: items.slice(), index: currentIndex };
  }
  const next = items.slice();
  const [moved] = next.splice(from, 1);
  next.splice(to, 0, moved);
  let current = currentIndex;
  if (from === currentIndex) current = to;
  else if (from < currentIndex && to >= currentIndex) current = currentIndex - 1;
  else if (to <= currentIndex && from > currentIndex) current = currentIndex + 1;
  return { items: next, index: current };
}

/**
 * Move a video to right after the current one ("Play next"). The destination
 * is an index into the list after the moved video is removed (the same
 * convention as moveQueueItem): removing an earlier video shifts the current
 * one down by one, so its next slot is the current index itself, not
 * current + 1. When the current video is last that is the end of the
 * shortened list, i.e. the moved video lands last, right after it.
 */
export function moveToPlayNext<T>(
  items: T[],
  from: number,
  currentIndex: number,
): { items: T[]; index: number } {
  if (
    from < 0 ||
    from >= items.length ||
    currentIndex < 0 ||
    currentIndex >= items.length ||
    from === currentIndex
  ) {
    return { items: items.slice(), index: currentIndex };
  }
  const to = from < currentIndex ? currentIndex : currentIndex + 1;
  return moveQueueItem(items, from, to, currentIndex);
}

/**
 * The indexes still to play, in play order. With repeat all the queue wraps
 * once, so at the last video the first ones come up next again.
 */
export function upNextIndexes(length: number, currentIndex: number, repeat: RepeatMode): number[] {
  if (length === 0) return [];
  const indexes: number[] = [];
  for (let step = 1; step < length; step += 1) {
    let index = currentIndex + step;
    if (index >= length) {
      if (repeat !== "all") break;
      index -= length;
    }
    if (index === currentIndex) break;
    indexes.push(index);
  }
  return indexes;
}

export function repeatLabel(repeat: RepeatMode): string {
  if (repeat === "one") return "Repeat one";
  if (repeat === "all") return "Repeat all";
  return "Repeat off";
}

export function nextRepeat(repeat: RepeatMode): RepeatMode {
  if (repeat === "off") return "one";
  if (repeat === "one") return "all";
  return "off";
}
