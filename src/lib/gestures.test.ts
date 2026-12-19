import { describe, expect, it } from "vitest";
import { isDoubleTap, tapZone, wheelStep, wheelTarget } from "./gestures";

describe("wheel gestures", () => {
  it("seeks on the left half and changes volume on the right", () => {
    expect(wheelTarget({ pointerX: 100, width: 1000, overTimeline: false, hasMedia: true })).toBe("seek");
    expect(wheelTarget({ pointerX: 800, width: 1000, overTimeline: false, hasMedia: true })).toBe("volume");
  });

  it("always seeks over the timeline", () => {
    expect(wheelTarget({ pointerX: 800, width: 1000, overTimeline: true, hasMedia: true })).toBe("seek");
  });

  it("does nothing without media", () => {
    expect(wheelTarget({ pointerX: 800, width: 1000, overTimeline: false, hasMedia: false })).toBe("none");
  });

  it("turns wheel up into forward or louder", () => {
    expect(wheelStep(-100)).toBe(1);
    expect(wheelStep(100)).toBe(-1);
    expect(wheelStep(0)).toBe(0);
  });
});

describe("touch taps", () => {
  it("splits the window into skip zones", () => {
    expect(tapZone(10, 900)).toBe("back");
    expect(tapZone(450, 900)).toBe("play");
    expect(tapZone(890, 900)).toBe("forward");
  });

  it("detects a quick second tap", () => {
    expect(isDoubleTap(1000, 1200)).toBe(true);
    expect(isDoubleTap(1000, 1600)).toBe(false);
    expect(isDoubleTap(0, 100)).toBe(false);
  });
});
