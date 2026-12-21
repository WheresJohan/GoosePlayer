import { describe, expect, it } from "vitest";
import {
  SKIP_LEAD_SECONDS,
  autoSkipEnabled,
  chapterEndTime,
  upcomingSkipChapter,
} from "./chapters";

const chapters = [
  { time: 0, title: "Cold open" },
  { time: 45, title: "Recap" },
  { time: 75, title: "Part A" },
  { time: 600, title: "Credits" },
];

describe("smart skip offers", () => {
  it("offers the next chapter inside the lead window, not before it", () => {
    expect(upcomingSkipChapter(chapters, 45 - SKIP_LEAD_SECONDS - 1)).toBeNull();
    const soon = upcomingSkipChapter(chapters, 45 - SKIP_LEAD_SECONDS);
    expect(soon).toMatchObject({ index: 1, kind: "recap" });
    expect(upcomingSkipChapter(chapters, 44)).toMatchObject({ index: 1, kind: "recap" });
  });

  it("does not treat the chapter already playing as upcoming", () => {
    expect(upcomingSkipChapter(chapters, 45)).toBeNull();
    expect(upcomingSkipChapter(chapters, 50)).toBeNull();
  });

  it("leaves an ordinary next chapter alone", () => {
    const ordinary = [
      { time: 0, title: "Part A" },
      { time: 30, title: "Part B" },
    ];
    expect(upcomingSkipChapter(ordinary, 25)).toBeNull();
  });

  it("maps each kind to its own automatic-skip switch", () => {
    const settings = { skipIntro: true, skipRecap: false, skipCredits: true };
    expect(autoSkipEnabled("intro", settings)).toBe(true);
    expect(autoSkipEnabled("recap", settings)).toBe(false);
    expect(autoSkipEnabled("credits", settings)).toBe(true);
  });

  it("lands on the next chapter, or the file end for the last chapter", () => {
    expect(chapterEndTime(chapters, 1, 700)).toBe(75);
    expect(chapterEndTime(chapters, 3, 700)).toBe(700);
    expect(chapterEndTime(chapters, 3, 0)).toBeNull();
    expect(chapterEndTime(chapters, 9, 700)).toBeNull();
  });
});
