/**
 * Queue store: holds an ordered list of queue entries and offers reorder,
 * playlist save/load and natural sorting. Backed by the SQLite queue through
 * `queueApi`; all mutations mirror to the store so the UI updates instantly.
 */
import type { QueueAdd, QueueEntry } from "./history";
import { queueApi } from "./history";

export interface QueueStoreState {
  entries: QueueEntry[];
  currentIndex: number;
  loading: boolean;
  error: string | null;
}

/** Compare strings so numbers compare numerically ("episode 2" before "episode 10"). */
export function naturalCompare(a: string, b: string): number {
  const re = /(\d+)|(\D+)/g;
  const left = a.match(re) ?? [];
  const right = b.match(re) ?? [];
  for (let i = 0; i < Math.max(left.length, right.length); i += 1) {
    const l = left[i];
    const r = right[i];
    if (l === undefined) return -1;
    if (r === undefined) return 1;
    const ln = /^\d/.test(l);
    const rn = /^\d/.test(r);
    if (ln && rn) {
      const diff = BigInt(l) - BigInt(r);
      if (diff !== 0n) return diff < 0n ? -1 : 1;
    } else {
      const cmp = l.toLowerCase().localeCompare(r.toLowerCase());
      if (cmp !== 0) return cmp;
    }
  }
  return 0;
}

/** Move an item in an array without mutating the input. */
export function reorder<T>(items: T[], from: number, to: number): T[] {
  if (from < 0 || from >= items.length || to < 0 || to >= items.length) {
    return items.slice();
  }
  const next = items.slice();
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item);
  return next;
}

/**
 * A minimal reactive store with Svelte 5 `$state`-like behaviour that also
 * works in plain TS tests: callers subscribe with `subscribe` and read `state`.
 */
export class QueueStore {
  state: QueueStoreState = {
    entries: [],
    currentIndex: -1,
    loading: false,
    error: null,
  };

  private listeners = new Set<(state: QueueStoreState) => void>();

  subscribe(fn: (state: QueueStoreState) => void): () => void {
    this.listeners.add(fn);
    fn(this.state);
    return () => this.listeners.delete(fn);
  }

  private emit(next: QueueStoreState) {
    this.state = next;
    for (const fn of this.listeners) fn(next);
  }

  /** Pull the current queue from SQLite. */
  async load(): Promise<void> {
    this.emit({ ...this.state, loading: true, error: null });
    try {
      const entries = await queueApi.get();
      this.emit({ ...this.state, entries, loading: false });
    } catch (error) {
      this.emit({ ...this.state, loading: false, error: String(error) });
    }
  }

  /** Replace the queue with a new list of sources. */
  async set(items: QueueAdd[]): Promise<void> {
    try {
      const entries = await queueApi.set(items);
      this.emit({ ...this.state, entries, error: null });
    } catch (error) {
      this.emit({ ...this.state, error: String(error) });
    }
  }

  /**
   * Reorder optimistically, then persist. If persistence fails the old order
   * is restored and the error is surfaced.
   */
  async reorder(from: number, to: number): Promise<void> {
    const before = this.state.entries;
    if (from === to || from < 0 || from >= before.length || to < 0 || to >= before.length) {
      return;
    }
    const optimistic = reorder(before, from, to).map((entry, index) => ({
      ...entry,
      position: index,
    }));
    this.emit({ ...this.state, entries: optimistic });
    try {
      const entries = await queueApi.reorder(from, to);
      this.emit({ ...this.state, entries, error: null });
    } catch (error) {
      this.emit({ ...this.state, entries: before, error: String(error) });
    }
  }

  /** Sort the current queue naturally and persist the new order. */
  async sortNaturally(): Promise<void> {
    const sorted = this.state.entries
      .slice()
      .sort((a, b) => naturalCompare(a.title, b.title) || naturalCompare(a.source, b.source));
    const adds: QueueAdd[] = sorted.map((e) => ({ source: e.source, title: e.title }));
    await this.set(adds);
  }

  /** Save the persisted queue to an m3u/m3u8 file. */
  async save(path: string): Promise<number> {
    try {
      const result = await queueApi.save(path);
      return result.count;
    } catch (error) {
      this.emit({ ...this.state, error: String(error) });
      throw error;
    }
  }

  /** Load a playlist file, optionally natural-sorting its entries. */
  async loadPlaylist(path: string, natural = true): Promise<number> {
    this.emit({ ...this.state, loading: true, error: null });
    try {
      const result = await queueApi.load(path, natural);
      this.emit({ ...this.state, entries: result.entries, loading: false });
      return result.count;
    } catch (error) {
      this.emit({ ...this.state, loading: false, error: String(error) });
      throw error;
    }
  }

  moveUp(index: number): Promise<void> {
    return this.reorder(index, index - 1);
  }

  moveDown(index: number): Promise<void> {
    return this.reorder(index, index + 1);
  }
}

export const queueStore = new QueueStore();
