import { isSubtitlePath, type Track } from "./types";
import { isLocalMediaPath } from "./timing";

// Match history::source_key for Windows files. Keep the spelling passed to mpv.
function pathKey(path: string) {
  return path.trim().replaceAll("/", "\\").toLowerCase();
}

export function subtitleKey(source: string, disk: string | null) {
  return "gooseplayer.subtitle." + JSON.stringify([pathKey(source), disk]);
}

export function rememberSubtitle(key: string, track: Track | null, disk: string | null = null) {
  if (!key) return;
  try {
    // An unidentified sidecar must never be reopened by drive letter alone.
    if (track?.external && (!disk || !track.externalPath || !isLocalMediaPath(track.externalPath) ||
        !isSubtitlePath(track.externalPath))) {
      localStorage.removeItem(key);
      return;
    }
    const value = track ? {
      id: track.id, lang: track.lang, title: track.title, codec: track.codec,
      external: track.external, path: track.externalPath, disk,
    } : "off";
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Storage may be unavailable or full. Playback must still work.
  }
}

/** The stored language, for a sidecar that mpv has not listed yet. */
export function savedSubtitleLang(key: string): string | null {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null")?.lang || null;
  } catch {
    return null;
  }
}

export async function subtitleChoice(
  key: string,
  tracks: Track[],
  onSameDisk: (path: string, disk: string) => Promise<boolean>,
): Promise<number | string | null> {
  if (!key) return null;
  try {
    const saved = JSON.parse(localStorage.getItem(key) ?? "null");
    if (saved === "off") return "no";
    if (!saved || !Number.isInteger(saved.id)) return null;
    if (saved.external) {
      const { path, disk } = saved;
      if (typeof path !== "string" || !isLocalMediaPath(path) || !isSubtitlePath(path)) return null;
      if (typeof disk !== "string" || !disk || !(await onSameDisk(path, disk))) return null;
      const same = tracks.filter(t => t.external && t.externalPath && pathKey(t.externalPath) === pathKey(path));
      return same.find(t => t.id === saved.id)?.id ?? same[0]?.id ?? path;
    }
    const matching = tracks.filter(t => !t.external && t.lang === saved.lang &&
      t.title === saved.title && t.codec === saved.codec);
    return matching.find(t => t.id === saved.id)?.id ?? (matching.length === 1 ? matching[0].id : null);
  } catch {
    return null;
  }
}
