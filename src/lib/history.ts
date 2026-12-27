/**
 * TypeScript wrappers for the history/queue Tauri commands implemented in
 * `src-tauri/src/history.rs`. Integration into `src/lib/api.ts` is optional:
 * these functions call `invoke` directly so no existing file needs editing.
 */
import { invoke } from "@tauri-apps/api/core";

export type HistoryKind = "file" | "url" | "station" | string;

export interface HistoryEntry {
  id: number;
  source: string;
  title: string;
  kind: HistoryKind;
  position: number;
  duration: number;
  updated: number;
  /** The disk the file was on; empty when it is not known. */
  volume?: string;
}

export interface HistoryRecord {
  source: string;
  title: string;
  kind: HistoryKind;
  position: number;
  duration: number;
}

export interface QueueEntry {
  id: number;
  source: string;
  title: string;
  position: number;
  kind?: string;
  duration?: number | null;
}

export interface QueueAdd {
  source: string;
  title: string;
  kind?: string;
  duration?: number | null;
}

export interface SaveResult {
  path: string;
  count: number;
}

export interface LoadResult {
  entries: QueueEntry[];
  count: number;
}

export const historyApi = {
  record: (record: HistoryRecord, session?: number) =>
    invoke<HistoryEntry>(
      "history_record",
      session == null ? { record } : { record, session },
    ),
  recent: (limit = 50) => invoke<HistoryEntry[]>("history_recent", { limit }),
  inProgress: (limit = 20) =>
    invoke<HistoryEntry[]>("history_in_progress", { limit }),
  search: (query: string, limit = 50) =>
    invoke<HistoryEntry[]>("history_search", { query, limit }),
  /** Without `volume`: for the disk that is at the path now. */
  resume: (source: string, enabled: boolean, volume?: string) =>
    invoke<number | null>(
      "history_resume",
      volume === undefined ? { source, enabled } : { source, enabled, volume },
    ),
  clear: () => invoke<void>("history_clear"),
  clearOne: (source: string, volume?: string) =>
    invoke<void>("history_clear_one", volume === undefined ? { source } : { source, volume }),
  /** Hides one entry from Recent; its resume point and library state stay. */
  removeRecent: (id: number) => invoke<void>("history_remove_recent", { id }),
  clearInProgress: () => invoke<number>("history_clear_in_progress"),
};

export const queueApi = {
  get: () => invoke<QueueEntry[]>("queue_get"),
  set: (items: QueueAdd[]) => invoke<QueueEntry[]>("queue_set", { items }),
  reorder: (from: number, to: number) =>
    invoke<QueueEntry[]>("queue_reorder_cmd", { from, to }),
  save: (path: string) => invoke<SaveResult>("queue_save", { path }),
  load: (path: string, natural = true) =>
    invoke<LoadResult>("queue_load", { path, natural }),
};
