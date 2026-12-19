import { describe, expect, it } from "vitest";
import { nextIndex, nextRepeat, nextUntriedIndex, prevIndex } from "./queue";

const items = [{ name: "one" }, { name: "two" }, { name: "three" }];

describe("queue navigation", () => {
  it("moves forward and stops at the end when repeat is off", () => {
    expect(nextIndex({ items, index: 0, repeat: "off" })).toBe(1);
    expect(nextIndex({ items, index: 2, repeat: "off" })).toBeNull();
  });

  it("wraps with repeat all", () => {
    expect(nextIndex({ items, index: 2, repeat: "all" })).toBe(0);
    expect(prevIndex({ items, index: 0, repeat: "all" })).toBe(2);
  });

  it("does not auto-advance with repeat one", () => {
    expect(nextIndex({ items, index: 1, repeat: "one" }, true)).toBeNull();
    expect(nextIndex({ items, index: 1, repeat: "one" }, false)).toBe(2);
  });

  it("handles a single file", () => {
    expect(nextIndex({ items: [items[0]], index: 0, repeat: "all" })).toBeNull();
    expect(prevIndex({ items: [items[0]], index: 0, repeat: "all" })).toBeNull();
  });

  it("handles an empty queue", () => {
    expect(nextIndex({ items: [], index: -1, repeat: "all" })).toBeNull();
  });

  it("cycles repeat modes", () => {
    expect(nextRepeat("off")).toBe("one");
    expect(nextRepeat("one")).toBe("all");
    expect(nextRepeat("all")).toBe("off");
  });
});

describe("queue after a failed entry", () => {
  const episodes = [
    { name: "ep1.mp4", path: "ep1" },
    { name: "Garbage.mp4", path: "bad" },
    { name: "ep2.mp4", path: "ep2" },
  ];

  it("skips the broken entry and goes on with the next one", () => {
    expect(nextUntriedIndex({ items: episodes, index: 1, repeat: "off" }, new Set(["bad"]))).toBe(2);
  });

  it("ends the pass when the last entry failed and repeat is off", () => {
    expect(nextUntriedIndex({ items: episodes, index: 2, repeat: "off" }, new Set(["bad"]))).toBeNull();
  });

  it("skips several failed entries", () => {
    expect(
      nextUntriedIndex({ items: episodes, index: 0, repeat: "off" }, new Set(["bad", "ep2"])),
    ).toBeNull();
  });

  it("wraps with repeat all but still skips failed entries", () => {
    expect(nextUntriedIndex({ items: episodes, index: 2, repeat: "all" }, new Set(["bad"]))).toBe(0);
    expect(
      nextUntriedIndex({ items: episodes, index: 2, repeat: "all" }, new Set(["bad", "ep1", "ep2"])),
    ).toBeNull();
  });
});
