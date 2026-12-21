/**
 * C5: chapter names that mean "intro", "recap" or "credits".
 *
 * The whole chapter name is matched, without case, and digits may follow the
 * word ("Opening 2", "ED1"). A word inside a longer name does not count:
 * "Operation", "Edward" and "Introduction to chess" are ordinary chapters.
 */
export type ChapterKind = "intro" | "recap" | "credits";

const GROUPS: { kind: ChapterKind; words: string[] }[] = [
  { kind: "intro", words: ["opening", "op", "intro", "introduction"] },
  { kind: "recap", words: ["recap", "previously", "previously on"] },
  { kind: "credits", words: ["ending", "ed", "credits", "end credits", "outro"] },
];

export function chapterKind(name: string): ChapterKind | null {
  const text = name.trim().toLowerCase();
  if (!text) return null;
  for (const group of GROUPS) {
    for (const word of group.words) {
      if (new RegExp(`^${word}\\s*\\d*$`).test(text)) return group.kind;
    }
  }
  return null;
}

export function skipLabel(kind: ChapterKind): string {
  if (kind === "intro") return "Skip intro";
  if (kind === "recap") return "Skip recap";
  return "Skip credits";
}

/** How long before a skippable chapter starts its skip button is offered. */
export const SKIP_LEAD_SECONDS = 10;

export interface SkipSettings {
  skipIntro: boolean;
  skipRecap: boolean;
  skipCredits: boolean;
}

/** Whether this kind is set to skip itself automatically. */
export function autoSkipEnabled(kind: ChapterKind, settings: SkipSettings): boolean {
  if (kind === "intro") return settings.skipIntro;
  if (kind === "recap") return settings.skipRecap;
  return settings.skipCredits;
}

export interface UpcomingSkip {
  index: number;
  kind: ChapterKind;
  chapter: { title: string; time: number };
}

/**
 * The next skippable chapter that has not started yet but starts within the
 * lead window. A chapter the playhead is already inside is the caller's
 * current-chapter case, not an upcoming one.
 */
export function upcomingSkipChapter(
  chapters: { title: string; time: number }[],
  position: number,
  leadSeconds: number = SKIP_LEAD_SECONDS,
): UpcomingSkip | null {
  for (let index = 0; index < chapters.length; index += 1) {
    const chapter = chapters[index];
    if (chapter.time <= position) continue;
    if (chapter.time - position > leadSeconds) return null;
    const kind = chapterKind(chapter.title);
    return kind ? { index, kind, chapter } : null;
  }
  return null;
}

/**
 * Where skipping this chapter lands: the next chapter's start, or the end of
 * the file for the last chapter. Null when that end is not known yet (a live
 * stream's credits), so no offer is made that would seek nowhere.
 */
export function chapterEndTime(
  chapters: { title: string; time: number }[],
  index: number,
  duration: number,
): number | null {
  const chapter = chapters[index];
  if (!chapter) return null;
  const next = chapters[index + 1];
  const end = next ? next.time : duration;
  return end > chapter.time ? end : null;
}

/** The word the "Skipped …" message uses. */
export function kindWord(kind: ChapterKind): string {
  if (kind === "intro") return "intro";
  if (kind === "recap") return "recap";
  return "credits";
}
