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
