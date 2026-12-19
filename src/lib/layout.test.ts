import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import {
  DEFAULT_LAYOUT,
  deserializeLayout,
  layoutEquals,
  serializeLayout,
  validateLayout,
  validateLayoutValue,
} from "./layout";

describe("validateLayoutValue", () => {
  it("clamps to the allowed band", () => {
    expect(validateLayoutValue("dockOpacity", 0.1)).toBe(0.35);
    expect(validateLayoutValue("dockOpacity", 2)).toBe(1);
    expect(validateLayoutValue("dockSize", 1.1)).toBe(1.1);
    expect(validateLayoutValue("thumbnailSize", 999)).toBe(320);
  });

  it("falls back on invalid numbers", () => {
    expect(validateLayoutValue("thumbnailSize", "big")).toBe(DEFAULT_LAYOUT.thumbnailSize);
    expect(validateLayoutValue("dockOpacity", NaN)).toBe(DEFAULT_LAYOUT.dockOpacity);
  });
});

describe("validateLayout", () => {
  it("fills missing fields with defaults", () => {
    expect(validateLayout({ dockPosition: "top" })).toEqual({ ...DEFAULT_LAYOUT, dockPosition: "top" });
  });

  it("normalises bad input without throwing", () => {
    expect(validateLayout(null)).toEqual(DEFAULT_LAYOUT);
    expect(validateLayout({ dockPosition: "side", thumbnailSize: 1 })).toEqual({
      ...DEFAULT_LAYOUT,
      thumbnailSize: 64,
    });
  });
});

describe("serialize / deserialize", () => {
  it("round-trips a layout", () => {
    const layout = validateLayout({ dockPosition: "top", dockOpacity: 0.6, dockSize: 1.2, thumbnailSize: 200 });
    const json = JSON.stringify(serializeLayout(layout));
    expect(deserializeLayout(json)).toEqual(layout);
  });

  it("reads an object directly and survives broken JSON", () => {
    expect(deserializeLayout({ dockSize: 0.9 }).dockSize).toBe(0.9);
    expect(deserializeLayout("{not json")).toEqual(DEFAULT_LAYOUT);
  });
});

describe("layoutEquals", () => {
  it("compares normalised layouts", () => {
    expect(layoutEquals(DEFAULT_LAYOUT, validateLayout({}))).toBe(true);
    expect(layoutEquals(DEFAULT_LAYOUT, validateLayout({ dockPosition: "top" }))).toBe(false);
  });
});

describe("the dock at every size", () => {
  // The size scales the whole dock, so its own width must shrink by as much.
  const widths = [...readFileSync("src/app.css", "utf8").matchAll(/\n\s*\.dock \{[^}]*?\n\s*width: ([^;]+);/g)].map((match) => match[1]);

  it("has the width rule of the wide and of the narrow window", () => {
    expect(widths).toHaveLength(2);
  });

  it.each([640, 760, 1280, 2560])("stays inside a window of %i pixels", (window) => {
    for (const size of [0.8, 1, 1.4]) {
      for (const rule of widths) {
        const width = Function(
          "min", "max",
          `return ${rule.replace(/calc/g, "").replace(/100vw/g, String(window)).replace(/px/g, "").replace(/var\(--dock-scale, 1\)/g, String(size))}`,
        )(Math.min, Math.max) as number;
        expect(width * size).toBeLessThanOrEqual(window - 24 + 0.001);
      }
    }
  });
});
