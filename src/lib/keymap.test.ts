import { describe, expect, it } from "vitest";
import { chordParts, eventToChord, findAction, findConflicts, isTypingTarget } from "./keymap";

function key(
  value: string,
  modifiers: Partial<{ ctrl: boolean; alt: boolean; shift: boolean; meta: boolean }> = {},
) {
  return {
    key: value,
    ctrlKey: Boolean(modifiers.ctrl),
    altKey: Boolean(modifiers.alt),
    shiftKey: Boolean(modifiers.shift),
    metaKey: Boolean(modifiers.meta),
  };
}

describe("eventToChord", () => {
  it("maps the defaults", () => {
    expect(eventToChord(key(" "))).toBe("Space");
    expect(eventToChord(key("k"))).toBe("K");
    expect(eventToChord(key("K", { shift: true }))).toBe("Shift+K");
    expect(eventToChord(key("?", { shift: true }))).toBe("?");
    expect(eventToChord(key(","))).toBe(",");
    expect(eventToChord(key("["))).toBe("[");
    expect(eventToChord(key("ArrowLeft"))).toBe("ArrowLeft");
    expect(eventToChord(key("ArrowLeft", { shift: true }))).toBe("Shift+ArrowLeft");
    expect(eventToChord(key("PageDown"))).toBe("PageDown");
  });

  it("puts modifiers in a fixed order", () => {
    expect(eventToChord(key("s", { ctrl: true, shift: true }))).toBe("Ctrl+Shift+S");
    expect(eventToChord(key("z", { alt: true }))).toBe("Alt+Z");
  });

  it("ignores bare modifier presses", () => {
    expect(eventToChord(key("Shift", { shift: true }))).toBeNull();
    expect(eventToChord(key("Control", { ctrl: true }))).toBeNull();
  });

  it("keeps digits and shifted digits distinct", () => {
    expect(eventToChord(key("5"))).toBe("5");
    expect(eventToChord(key("%", { shift: true }))).toBe("%");
  });
});

describe("findAction", () => {
  const bindings = [
    { action: "play-pause", chords: ["Space", "K"] },
    { action: "mute", chords: ["M"] },
  ];

  it("finds the action for a chord", () => {
    expect(findAction(bindings, "K")).toBe("play-pause");
    expect(findAction(bindings, "M")).toBe("mute");
    expect(findAction(bindings, "X")).toBeNull();
  });
});

describe("findConflicts", () => {
  it("reports a chord used twice", () => {
    const conflicts = findConflicts([
      { action: "one", chords: ["Ctrl+K"] },
      { action: "two", chords: ["Ctrl+K", "Z"] },
      { action: "three", chords: ["Z"] },
    ]);
    expect(conflicts.get("Ctrl+K")).toEqual(["one", "two"]);
    expect(conflicts.get("Z")).toEqual(["two", "three"]);
  });
});

describe("chordParts", () => {
  it("turns names into readable keys", () => {
    expect(chordParts("Ctrl+Shift+ArrowLeft")).toEqual(["Ctrl", "Shift", "\u2190"]);
    expect(chordParts("PageDown")).toEqual(["PgDn"]);
  });
});

describe("isTypingTarget", () => {
  it("recognises form fields", () => {
    const input = document.createElement("input");
    const div = document.createElement("div");
    expect(isTypingTarget(input)).toBe(true);
    expect(isTypingTarget(div)).toBe(false);
  });
});

describe("settings-full never shadows a custom chord (P6.3, review M1)", () => {
  // The Rust side (keys.rs) only fills settings-full's default when no stored
  // binding owns Ctrl+Q. These two maps are what that produces on the page:
  // one after an upgrade of a custom map, one fresh.
  const upgraded = [
    { action: "quick-settings", label: "Quick settings", group: "View", chords: ["Q"], editable: true },
    { action: "queue-panel", label: "Play queue", group: "View", chords: ["Ctrl+Q"], editable: true },
    { action: "settings-full", label: "Settings", group: "App", chords: [], editable: true },
  ];
  const fresh = [
    { action: "quick-settings", label: "Quick settings", group: "View", chords: ["Q"], editable: true },
    { action: "queue-panel", label: "Play queue", group: "View", chords: ["Ctrl+Shift+Q"], editable: true },
    { action: "settings-full", label: "Settings", group: "App", chords: ["Ctrl+Q"], editable: true },
  ];

  it("keeps the owner's Ctrl+Q on their action after an upgrade", () => {
    expect(findAction(upgraded, "Ctrl+Q")).toBe("queue-panel");
    expect(findConflicts(upgraded).size).toBe(0);
  });

  it("gives a fresh keymap Ctrl+Q for the full Settings page, and plain Q stays quick settings", () => {
    expect(findAction(fresh, "Ctrl+Q")).toBe("settings-full");
    expect(findAction(fresh, "Q")).toBe("quick-settings");
    expect(findConflicts(fresh).size).toBe(0);
  });
});
