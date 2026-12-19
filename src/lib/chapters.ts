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

/** The word the "Skipped …" message uses. */
export function kindWord(kind: ChapterKind): string {
  if (kind === "intro") return "intro";
  if (kind === "recap") return "recap";
  return "credits";
}
