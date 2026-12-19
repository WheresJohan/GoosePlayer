import type { SubtitleStyle } from "./types";

export function normalizeColor(input: string, fallback = "#FFFFFF"): string {
  const text = input.trim();
  if (/^#[0-9a-fA-F]{6}$/.test(text)) return text.toUpperCase();
  if (/^#[0-9a-fA-F]{3}$/.test(text)) {
    const hex = text.slice(1);
    return `#${hex[0]}${hex[0]}${hex[1]}${hex[1]}${hex[2]}${hex[2]}`.toUpperCase();
  }
  return fallback;
}

/**
 * C turns subtitles back on with the track that was on before it turned them
 * off, not the first one in the file.
 */
export function subtitleTrackToRestore(
  lastId: number | null,
  tracks: { id: number }[],
): number | null {
  if (!tracks.length) return null;
  if (lastId !== null && tracks.some((track) => track.id === lastId)) return lastId;
  return tracks[0].id;
}

/** F10.2: mpv names the three bitmap subtitle codecs; the codec, not the
 * `image` flag (which marks cover art), decides whether OCR can read it. */
export function isPictureSubtitle(track: { codec?: string; image?: boolean }): boolean {
  return ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"].includes((track.codec ?? "").toLowerCase());
}

/** mpv properties for F2's subtitle styling. */
export function subtitleProperties(style: SubtitleStyle): Record<string, string | number> {
  return {
    "sub-font": style.fontFamily || "Segoe UI",
    "sub-font-size": style.fontSize,
    "sub-color": normalizeColor(style.color, "#FFFFFF"),
    "sub-border-size": style.borderSize,
    "sub-border-color": normalizeColor(style.borderColor, "#000000"),
    "sub-shadow-offset": style.shadowOffset,
    "sub-pos": style.position,
    // "no" keeps the ASS styling the subtitle author wrote.
    "sub-ass-override": style.assOverride ? "force" : "no",
    "sub-bold": style.bold ? "yes" : "no",
  };
}
