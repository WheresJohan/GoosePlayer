function pad(value: number): string {
  return value < 10 ? `0${value}` : String(value);
}

/** 65 -> "1:05", 3725 -> "1:02:05". Negative or unknown reads as 0:00. */
export function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
  const total = Math.floor(seconds + 0.0001);
  const h = Math.floor(total / 3600);
  const m = Math.floor(total / 60) % 60;
  const s = total % 60;
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

/** 3725.4 -> "1:02:05.4" (used in the stats overlay). */
export function formatPreciseTime(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds)) return "—";
  const whole = Math.floor(seconds);
  const tenths = Math.floor((seconds - whole) * 10);
  return `${formatTime(whole)}.${tenths}`;
}

/**
 * Accepts "95", "1:35", "0:01:35", and "+30"/"-15" relative to `current`.
 * Returns null when the text is not a time, and clamps to the duration.
 */
export function parseTimecode(text: string, current = 0, duration = Number.POSITIVE_INFINITY): number | null {
  const raw = text.trim().replace(",", ".");
  if (!raw) return null;
  const relative = raw.startsWith("+") || raw.startsWith("-");
  const body = relative ? raw.slice(1) : raw;
  if (!/^\d+(\.\d+)?(:\d+(\.\d+)?){0,2}$/.test(body)) return null;

  const parts = body.split(":").map((part) => Number(part));
  if (parts.some((part) => !Number.isFinite(part))) return null;

  let seconds: number;
  if (parts.length === 1) {
    seconds = parts[0];
  } else if (parts.length === 2) {
    if (parts[1] >= 60) return null;
    seconds = parts[0] * 60 + parts[1];
  } else {
    if (parts[1] >= 60 || parts[2] >= 60) return null;
    seconds = parts[0] * 3600 + parts[1] * 60 + parts[2];
  }

  if (relative) {
    seconds = current + (raw.startsWith("-") ? -seconds : seconds);
  }
  if (!Number.isFinite(duration)) return Math.max(0, seconds);
  return Math.min(Math.max(0, seconds), Math.max(0, duration));
}

/**
 * A decoder restart can move a paused file forward. Returns the position to
 * seek back to when it moved more than `tolerance` seconds, else null.
 */
export function restoreTarget(
  before: number | null,
  after: number | null,
  tolerance = 0.1,
): number | null {
  if (before === null || after === null) return null;
  if (!Number.isFinite(before) || !Number.isFinite(after)) return null;
  return Math.abs(after - before) > tolerance ? before : null;
}

export function formatDelay(seconds: number, stepMs: number): string {
  if (!Number.isFinite(seconds) || Math.abs(seconds) < 0.0005) return "0 ms";
  const ms = Math.round(seconds * 1000 / stepMs) * stepMs;
  return `${ms > 0 ? "+" : ""}${ms} ms`;
}

export function formatBytes(bytes: number | null): string {
  if (bytes === null || !Number.isFinite(bytes) || bytes <= 0) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 || unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

export function formatBitrate(bitsPerSecond: number | null): string {
  if (bitsPerSecond === null || !Number.isFinite(bitsPerSecond) || bitsPerSecond <= 0) return "—";
  if (bitsPerSecond >= 1_000_000) return `${(bitsPerSecond / 1_000_000).toFixed(1)} Mbps`;
  if (bitsPerSecond >= 1_000) return `${Math.round(bitsPerSecond / 1_000)} kbps`;
  return `${Math.round(bitsPerSecond)} bps`;
}

export function formatFps(value: number | null): string {
  if (value === null || !Number.isFinite(value) || value <= 0) return "—";
  // t-c2: trim zeros only behind a decimal point; a whole 240 is "240", not "24".
  if (value >= 100) return `${Math.round(value)} fps`;
  return `${value.toFixed(3).replace(/(\.\d*?)0+$/, "$1").replace(/\.$/, "")} fps`;
}

export function formatHz(value: number | null): string {
  if (value === null || !Number.isFinite(value) || value <= 0) return "—";
  return value >= 1000 ? `${(value / 1000).toFixed(1)} kHz` : `${Math.round(value)} Hz`;
}

export function formatChannels(value: number | null): string {
  if (value === null || !Number.isFinite(value) || value <= 0) return "—";
  if (value === 1) return "Mono";
  if (value === 2) return "Stereo";
  return `${value} channels`;
}

/** 1 -> "1 entry", 2 -> "2 entries". */
export function formatEntries(count: number): string {
  return `${count} ${count === 1 ? "entry" : "entries"}`;
}

/** "1 channel", not "1 channels" (L2). */
export function formatPlaylistChannels(count: number): string {
  return `${count} ${count === 1 ? "channel" : "channels"}`;
}

/** A Windows-safe stamp for screenshot names: 2026-12-05 14-03-22. */
export function fileStamp(date = new Date()): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}-${pad(date.getMinutes())}-${pad(date.getSeconds())}`;
}

export function dirName(path: string): string {
  const index = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return index > 0 ? path.slice(0, index) : path;
}

export function baseName(path: string): string {
  const index = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return index >= 0 ? path.slice(index + 1) : path;
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}
