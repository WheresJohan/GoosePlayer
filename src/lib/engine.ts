import { invoke } from "@tauri-apps/api/core";
import { listenEvents, observeProperties } from "tauri-plugin-libmpv-api";
import type {
  MpvEvent,
  MpvFormat,
  MpvObservableProperty,
} from "tauri-plugin-libmpv-api";

/**
 * The page's only way to mpv (S1). Every command and every write is checked
 * against the fixed lists in `src-tauri/src/mpv_guard.rs`; `loadfile` is built
 * there too, so no per-file option text ever comes from the page.
 */
export async function mpv(name: string, args: (string | number | boolean)[] = []): Promise<void> {
  await invoke("mpv_command", { name, args });
}

export function propText(value: string | number | boolean): string {
  return typeof value === "boolean" ? (value ? "yes" : "no") : String(value);
}

export async function setProp(name: string, value: string | number | boolean): Promise<void> {
  await invoke("mpv_set_property", { name, value: propText(value) });
}

export async function getProp<T = unknown>(name: string, format: MpvFormat = "string"): Promise<T | null> {
  try {
    return (await invoke("mpv_get_property", { name, format })) as T | null;
  } catch {
    return null;
  }
}

export type PlaybackOwner = { token: number; attempt: number; session: number; entry: number };

export type LoadResult = PlaybackOwner | "skipped" | "unbound" | null;

/** Rust adds the local-load guard and any start time. */
export async function loadMedia(
  path: string,
  start: number | null = null,
  session?: number,
  expectedVolume?: string,
  attempt = 0,
): Promise<LoadResult | "volume_refused" | "volume_refused_stop_failed" | null> {
  const args = session == null ? { path, start, attempt } : { path, start, session, attempt };
  return invoke("mpv_load", expectedVolume ? { ...args, expectedVolume } : args);
}

export async function onMpvEvent(handler: (event: MpvEvent) => void): Promise<() => void> {
  return listenEvents(handler);
}

export async function observe(
  properties: readonly MpvObservableProperty[],
  handler: (event: MpvEvent) => void,
): Promise<() => void> {
  return observeProperties(properties, handler);
}
