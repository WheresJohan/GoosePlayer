/**
 * Queue store: holds the single ordered queue used by the panel, playback and
 * persistence. Entries keep their playback metadata (duration, kind) and a
 * stable occurrence id so moving a duplicate path keeps the playing occurrence
 * selected. Mutations update both views optimistically and persist through
 * SQLite in order; a failure rolls back and surfaces the error.
 */
import type { QueueAdd, QueueEntry } from "./history";
import { queueApi } from "./history";
import type { QueueItem } from "./types";

export interface QueueStoreEntry extends QueueEntry {
  /** Stable in-memory occurrence id (duplicates stay distinct through moves). */
  uid?: number;
  duration?: number | null;
  kind?: string;
}

export interface QueueStoreState {
  entries: QueueStoreEntry[];
  currentIndex: number;
  loading: boolean;
  error: string | null;
}

export interface QueuePlaybackAdapter {
  /** Apply the store order/current occurrence to the live player queue. */
  replace(entries: QueueStoreEntry[], currentIndex: number): void;
  /** Play this occurrence in the existing ordered list. */
  play(index: number, entries: QueueStoreEntry[]): void | Promise<void>;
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

let nextOccurrenceUid = 1;

function cloneEntries(entries: QueueStoreEntry[]): QueueStoreEntry[] {
  return entries.map((entry) => ({ ...entry }));
}

export function queueEntriesFromItems(items: QueueItem[]): QueueStoreEntry[] {
  return items.map((item, index) => ({
    id: 0,
    uid: nextOccurrenceUid++,
    source: item.path,
    title: item.name,
    position: index,
    duration: item.duration,
    kind: item.kind,
  }));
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
  private adapter: QueuePlaybackAdapter | null = null;
  private revision = 0;
  private queueEpoch = 0;
  private persistChain: Promise<void> = Promise.resolve();
  private baseline: { entries: QueueStoreEntry[]; currentIndex: number } = {
    entries: [],
    currentIndex: -1,
  };

  attach(adapter: QueuePlaybackAdapter): void {
    this.adapter = adapter;
  }

  subscribe(fn: (state: QueueStoreState) => void): () => void {
    this.listeners.add(fn);
    fn(this.state);
    return () => this.listeners.delete(fn);
  }

  private emit(next: QueueStoreState) {
    this.state = next;
    for (const fn of this.listeners) fn(next);
  }

  private currentUid(entries: QueueStoreEntry[], index: number): number | undefined {
    if (index < 0 || index >= entries.length) return undefined;
    return entries[index]?.uid;
  }

  private indexOfUid(entries: QueueStoreEntry[], uid: number | undefined): number {
    if (uid === undefined) return -1;
    return entries.findIndex((entry) => entry.uid === uid);
  }

  private rememberBaseline(entries: QueueStoreEntry[], currentIndex: number) {
    this.baseline = { entries: cloneEntries(entries), currentIndex };
  }

  private ensureBaseline() {
    if (this.baseline.entries.length === 0 && this.state.entries.length > 0) {
      this.rememberBaseline(this.state.entries, this.state.currentIndex);
    }
  }

  private deferredRevision = -1;

  get queueRevision() { return this.revision; }

  /** Disk naming may update this list while its first native load is pending. */
  deferPlaybackSave(): void {
    this.deferredRevision = this.revision;
  }

  finishPlaybackSave(): void {
    if (this.deferredRevision !== this.revision) return;
    this.deferredRevision = -1;
    const { entries, currentIndex } = this.state;
    void this.enqueuePersist(entries, currentIndex, ++this.revision, false);
  }

  /** Replace the order/current occurrence from the live playback queue. */
  replaceFromPlayback(items: QueueItem[], index: number, persist = true): void {
    const entries = queueEntriesFromItems(items);
    this.queueEpoch += 1;
    this.revision += 1;
    const revision = this.revision;
    const currentIndex = index >= 0 && index < entries.length ? index : entries.length ? 0 : -1;
    this.emit({ ...this.state, entries, currentIndex, error: null });
    this.rememberBaseline(entries, currentIndex);
    if (persist && entries.length) {
      void this.enqueuePersist(entries, currentIndex, revision, false);
    }
  }

  /** Give entries another kind, in the visible list and the rollback copy. */
  setKinds(kindOf: (source: string, kind?: string) => string | undefined, persist = true): void {
    const change = (entries: QueueStoreEntry[]) =>
      entries.map((entry) => ({ ...entry, kind: kindOf(entry.source, entry.kind) }));
    this.baseline = { ...this.baseline, entries: change(this.baseline.entries) };
    const { currentIndex } = this.state;
    const entries = change(this.state.entries);
    this.emit({ ...this.state, entries });
    if (!persist || !entries.length || this.deferredRevision === this.revision) return;
    this.revision += 1;
    void this.enqueuePersist(entries, currentIndex, this.revision, false);
  }

  /** Player moved to another occurrence without changing the list order. */
  setCurrentIndex(index: number): void {
    if (index === this.state.currentIndex) return;
    this.emit({ ...this.state, currentIndex: index });
  }

  /** Home/start screen clears the live playback list without erasing storage. */
  clearPlayback(): void {
    this.queueEpoch += 1;
    this.revision += 1;
    this.emit({ ...this.state, entries: [], currentIndex: -1 });
    this.baseline = { entries: [], currentIndex: -1 };
  }

  /** Play one occurrence from the existing ordered list. */
  async play(index: number): Promise<void> {
    if (index < 0 || index >= this.state.entries.length) return;
    this.setCurrentIndex(index);
    await this.adapter?.play(index, this.state.entries);
  }

  private restoreBaseline(message: string): void {
    const playingUid = this.currentUid(this.state.entries, this.state.currentIndex);
    const restore = cloneEntries(this.baseline.entries);
    let currentIndex = this.indexOfUid(restore, playingUid);
    if (currentIndex < 0) {
      currentIndex = restore.length
        ? Math.min(Math.max(this.state.currentIndex, 0), restore.length - 1)
        : -1;
    }
    this.emit({
      ...this.state,
      entries: restore,
      currentIndex,
      error: message,
    });
    this.adapter?.replace(restore, currentIndex);
  }

  private enqueuePersist(
    entries: QueueStoreEntry[],
    currentIndex: number,
    revision: number,
    rollbackOnFailure: boolean,
  ): Promise<void> {
    const items: QueueAdd[] = entries.map((entry) => {
      const item: QueueAdd = { source: entry.source, title: entry.title };
      if (entry.kind) item.kind = entry.kind;
      if (entry.duration !== undefined && entry.duration !== null) item.duration = entry.duration;
      return item;
    });
    const epoch = this.queueEpoch;
    const job = this.persistChain.then(async () => {
      try {
        await queueApi.set(items);
        if (this.queueEpoch !== epoch) return; // Home or a new queue replaced this list
        // Even when a newer edit is already pending, this write is now the
        // last committed order and must be the rollback target if the newer
        // write fails. Do not replace the newer pending visible state.
        this.rememberBaseline(entries, this.baseline.currentIndex);
        if (this.revision === revision && this.state.error !== null) {
          this.emit({ ...this.state, error: null });
        }
      } catch (error) {
        if (this.queueEpoch !== epoch) return; // stale queue boundary
        const message = String(error);
        if (this.revision === revision && rollbackOnFailure) {
          this.restoreBaseline(message);
        } else {
          this.emit({ ...this.state, error: message });
        }
      }
    });
    this.persistChain = job;
    return job;
  }

  /** Pull the current queue from SQLite, discarding a response older than an edit. */
  async load(): Promise<void> {
    this.emit({ ...this.state, loading: true, error: null });
    try {
      await this.persistChain;
      const revision = this.revision;
      const rows = await queueApi.get();
      if (this.revision !== revision) {
        // A newer edit or playback change happened while SQLite was answering.
        this.emit({ ...this.state, loading: false });
        return;
      }
      const loaded = this.reconcileRows(rows, this.state.entries);
      const oldPlaying = this.currentUid(this.state.entries, this.state.currentIndex);
      let currentIndex = this.indexOfUid(loaded, oldPlaying);
      if (currentIndex < 0 && this.state.currentIndex < 0) {
        currentIndex = loaded.length ? 0 : -1;
      }
      this.queueEpoch += 1;
      this.revision += 1;
      this.emit({ ...this.state, entries: loaded, currentIndex, loading: false, error: null });
      this.rememberBaseline(loaded, currentIndex);
      this.adapter?.replace(loaded, currentIndex);
    } catch (error) {
      this.emit({ ...this.state, loading: false, error: String(error) });
    }
  }

  private reconcileRows(rows: QueueEntry[], existing: QueueStoreEntry[]): QueueStoreEntry[] {
    const pools = new Map<string, QueueStoreEntry[]>();
    for (const entry of existing) {
      const list = pools.get(entry.source) ?? [];
      list.push(entry);
      pools.set(entry.source, list);
    }
    return rows.map((row, index) => {
      const pool = pools.get(row.source);
      const match = pool?.shift();
      const storedKind = typeof row.kind === "string" && row.kind ? row.kind : undefined;
      const storedDuration =
        row.duration === undefined ? undefined : row.duration;
      return {
        id: row.id,
        uid: match?.uid ?? nextOccurrenceUid++,
        source: row.source,
        title: row.title,
        position: row.position ?? index,
        duration: match?.duration ?? storedDuration,
        kind: match?.kind ?? storedKind,
      };
    });
  }

  /** Replace the queue with a new list of sources. */
  async set(items: QueueAdd[]): Promise<void> {
    this.ensureBaseline();
    const entries = items.map((item, index) => ({
      id: 0,
      uid: nextOccurrenceUid++,
      source: item.source,
      title: item.title,
      position: index,
      kind: item.kind,
      duration: item.duration,
    }));
    const oldPlaying = this.currentUid(this.state.entries, this.state.currentIndex);
    const playingSource = this.state.entries[this.state.currentIndex]?.source;
    let currentIndex = 0;
    if (playingSource !== undefined) {
      currentIndex = entries.findIndex((entry) => entry.source === playingSource);
    } else if (!entries.length) {
      currentIndex = -1;
    }
    this.queueEpoch += 1;
    this.revision += 1;
    const revision = this.revision;
    this.emit({ ...this.state, entries, currentIndex, error: null });
    this.adapter?.replace(entries, currentIndex);
    await this.enqueuePersist(entries, currentIndex, revision, true);
  }

  /**
   * Persist `items` as the queue, then export the persisted queue to a
   * playlist file. If persisting fails (the store rolls back and records
   * the error) the export is aborted and throws, so the file is never
   * written from stale SQLite content presented as current.
   */
  async setAndSave(items: QueueAdd[], path: string): Promise<number> {
    await this.set(items);
    if (this.state.error) throw new Error(this.state.error);
    return this.save(path);
  }

  /** Replace the queue order optimistically, keeping the playing occurrence selected. */
  async reorder(from: number, to: number): Promise<void> {
    this.ensureBaseline();
    const before = this.state.entries;
    if (from === to || from < 0 || from >= before.length || to < 0 || to >= before.length) {
      return;
    }
    await this.applyOrder(reorder(before, from, to));
  }

  async shuffleUpcoming(): Promise<void> {
    const { entries, currentIndex } = this.state;
    const first = currentIndex + 1;
    if (currentIndex < 0 || entries.length - first < 2) return;
    this.ensureBaseline();
    const order = entries.slice();
    for (let i = order.length - 1; i > first; i--) {
      const j = first + Math.floor(Math.random() * (i - first + 1));
      [order[i], order[j]] = [order[j], order[i]];
    }
    if (order.every((entry, i) => entry === entries[i])) {
      [order[first], order[first + 1]] = [order[first + 1], order[first]];
    }
    await this.applyOrder(order);
  }

  private async applyOrder(order: QueueStoreEntry[]): Promise<void> {
    const playing = this.currentUid(this.state.entries, this.state.currentIndex);
    const moved = order.map((entry, index) => ({ ...entry, position: index }));
    const currentIndex = this.indexOfUid(moved, playing);
    this.revision += 1;
    const revision = this.revision;
    this.emit({ ...this.state, entries: moved, currentIndex, error: null });
    this.adapter?.replace(moved, currentIndex);
    await this.enqueuePersist(moved, currentIndex, revision, true);
  }

  /** Remove one occurrence optimistically, keeping the playing occurrence
   * selected (the next entry takes the slot when the playing one is
   * removed), and persist with rollback on failure. */
  async removeAt(index: number): Promise<void> {
    this.ensureBaseline();
    const before = this.state.entries;
    if (index < 0 || index >= before.length) return;
    const playing = this.currentUid(before, this.state.currentIndex);
    const entries = before
      .filter((_, position) => position !== index)
      .map((entry, position) => ({ ...entry, position }));
    let currentIndex = this.state.currentIndex < 0 ? -1 : this.indexOfUid(entries, playing);
    if (currentIndex < 0 && this.state.currentIndex >= 0) {
      currentIndex = entries.length ? Math.min(index, entries.length - 1) : -1;
    }
    this.revision += 1;
    const revision = this.revision;
    this.emit({ ...this.state, entries, currentIndex, error: null });
    this.adapter?.replace(entries, currentIndex);
    await this.enqueuePersist(entries, currentIndex, revision, true);
  }

  /** Sort the current queue naturally and persist the new order. */
  async sortNaturally(): Promise<void> {
    this.ensureBaseline();
    const before = this.state.entries;
    if (before.length < 2) return;
    const playing = this.currentUid(before, this.state.currentIndex);
    const sorted = before
      .slice()
      .sort((a, b) => naturalCompare(a.title, b.title) || naturalCompare(a.source, b.source))
      .map((entry, index) => ({ ...entry, position: index }));
    const currentIndex = this.indexOfUid(sorted, playing);
    this.revision += 1;
    const revision = this.revision;
    this.emit({ ...this.state, entries: sorted, currentIndex, error: null });
    this.adapter?.replace(sorted, currentIndex);
    await this.enqueuePersist(sorted, currentIndex, revision, true);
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

  /** Load a playlist file, synchronizing both the panel and playback order. */
  async loadPlaylist(path: string, natural = true): Promise<number> {
    this.emit({ ...this.state, loading: true, error: null });
    try {
      await this.persistChain;
      const revision = this.revision;
      const result = await queueApi.load(path, natural);
      if (this.revision !== revision) {
        this.emit({ ...this.state, loading: false });
        return result.count;
      }
      const entries = this.reconcileRows(result.entries, this.state.entries);
      const oldPlaying = this.state.entries[this.state.currentIndex];
      let currentIndex = -1;
      if (oldPlaying) {
        const sameSource = this.state.entries.filter((entry) => entry.source === oldPlaying.source);
        const rank = sameSource.findIndex((entry) => entry.uid === oldPlaying.uid);
        const candidates = entries.filter((entry) => entry.source === oldPlaying.source);
        const match = candidates[rank] ?? candidates[0];
        currentIndex = match ? entries.indexOf(match) : -1;
      } else if (entries.length) {
        currentIndex = 0;
      }
      this.queueEpoch += 1;
      this.revision += 1;
      this.emit({ ...this.state, entries, currentIndex, loading: false, error: null });
      this.rememberBaseline(entries, currentIndex);
      this.adapter?.replace(entries, currentIndex);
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
