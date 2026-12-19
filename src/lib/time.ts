export function formatTime(seconds: number, forceHours = false): string {
  if (!Number.isFinite(seconds) || seconds < 0) {
    return forceHours ? "0:00:00" : "0:00";
  }
  const total = Math.floor(seconds);
  const s = total % 60;
  const m = Math.floor(total / 60) % 60;
  const h = Math.floor(total / 3600);
  const pad = (value: number) => String(value).padStart(2, "0");
  if (h > 0 || forceHours) {
    return `${h}:${pad(m)}:${pad(s)}`;
  }
  return `${m}:${pad(s)}`;
}

export function formatTimestamp(date: Date): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}${pad(date.getMonth() + 1)}${pad(date.getDate())}-${pad(
    date.getHours(),
  )}${pad(date.getMinutes())}${pad(date.getSeconds())}`;
}

export function formatReadableStamp(date: Date): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours(),
  )}-${pad(date.getMinutes())}-${pad(date.getSeconds())}`;
}

export type ParsedTime =
  | { ok: true; seconds: number }
  | { ok: false; error: string };

/**
 * Accepts "1:23:45", "12:34", "75", "1:05.5" and "+30" / "-10" relative to now.
 * The result is clamped to the known duration.
 */
export function parseTimeInput(input: string, current: number, duration: number): ParsedTime {
  const text = input.trim();
  if (!text) {
    return { ok: false, error: "Type a time such as 1:23 or 12:34:56." };
  }

  const relative = text.startsWith("+") || text.startsWith("-");
  const sign = text.startsWith("-") ? -1 : 1;
  const body = relative ? text.slice(1).trim() : text;
  if (!body) {
    return { ok: false, error: "Type a time after the sign." };
  }

  const parts = body.split(":");
  if (parts.length > 3) {
    return { ok: false, error: "Use hours:minutes:seconds, minutes:seconds, or seconds." };
  }
  const numbers: number[] = [];
  for (const part of parts) {
    if (!/^\d+(\.\d+)?$/.test(part)) {
      return { ok: false, error: "That does not look like a time." };
    }
    numbers.push(Number(part));
  }
  if (numbers.length > 1 && numbers.some((n, i) => i > 0 && n >= 60)) {
    return { ok: false, error: "Minutes and seconds must be under 60." };
  }

  let seconds = 0;
  if (numbers.length === 3) {
    seconds = numbers[0] * 3600 + numbers[1] * 60 + numbers[2];
  } else if (numbers.length === 2) {
    seconds = numbers[0] * 60 + numbers[1];
  } else {
    seconds = numbers[0];
  }

  const target = relative ? current + sign * seconds : seconds;
  const clamped = Math.max(0, duration > 0 ? Math.min(target, duration) : target);
  return { ok: true, seconds: clamped };
}

export function formatDelay(seconds: number): string {
  const ms = Math.round(seconds * 1000);
  return `${ms > 0 ? "+" : ""}${ms} ms`;
}

export function formatSpeed(speed: number): string {
  return `${Number(speed.toFixed(2))}\u00d7`;
}

export function formatBitrate(bitsPerSecond: number | null): string {
  if (bitsPerSecond === null || !Number.isFinite(bitsPerSecond) || bitsPerSecond <= 0) {
    return "\u2014";
  }
  if (bitsPerSecond >= 1_000_000) {
    return `${(bitsPerSecond / 1_000_000).toFixed(1)} Mb/s`;
  }
  if (bitsPerSecond >= 1_000) {
    return `${Math.round(bitsPerSecond / 1_000)} kb/s`;
  }
  return `${Math.round(bitsPerSecond)} b/s`;
}

export function formatBytes(bytes: number | null): string {
  if (bytes === null || !Number.isFinite(bytes) || bytes <= 0) {
    return "\u2014";
  }
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value >= 10 || index === 0 ? Math.round(value) : value.toFixed(1)} ${units[index]}`;
}
