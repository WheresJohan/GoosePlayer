export interface KeyEventLike {
  key: string;
  code?: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

const MODIFIER_KEYS = new Set([
  "Control",
  "Shift",
  "Alt",
  "Meta",
  "CapsLock",
  "NumLock",
  "ScrollLock",
  "Dead",
  "Unidentified",
]);

const NAMED_KEYS = new Set([
  "Space",
  "Enter",
  "Escape",
  "Tab",
  "Backspace",
  "Delete",
  "Insert",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "ArrowLeft",
  "ArrowRight",
  "ArrowUp",
  "ArrowDown",
  "ContextMenu",
  "PrintScreen",
  "F1",
  "F2",
  "F3",
  "F4",
  "F5",
  "F6",
  "F7",
  "F8",
  "F9",
  "F10",
  "F11",
  "F12",
]);

/**
 * Turn a keyboard event into the canonical chord string stored in settings.
 * Letters keep Shift distinct ("Shift+K"); symbols use the character the user
 * actually typed ("?"), so "?" is one sensible key rather than Shift+/.
 */
export function eventToChord(event: KeyEventLike): string | null {
  if (MODIFIER_KEYS.has(event.key)) {
    return null;
  }

  let base = "";
  let shift = event.shiftKey;

  if (event.key === " ") {
    base = "Space";
  } else if (event.key.length === 1) {
    if (/[a-zA-Z]/.test(event.key)) {
      base = event.key.toUpperCase();
    } else {
      base = event.key;
      shift = false;
    }
  } else if (NAMED_KEYS.has(event.key)) {
    base = event.key;
  } else {
    return null;
  }

  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Ctrl");
  if (shift) parts.push("Shift");
  if (event.altKey) parts.push("Alt");
  if (event.metaKey) parts.push("Meta");
  parts.push(base);
  return parts.join("+");
}

const KEY_LABELS: Record<string, string> = {
  Space: "Space",
  Enter: "Enter",
  Escape: "Esc",
  Tab: "Tab",
  Backspace: "Backspace",
  Delete: "Del",
  Insert: "Ins",
  Home: "Home",
  End: "End",
  PageUp: "PgUp",
  PageDown: "PgDn",
  ArrowLeft: "\u2190",
  ArrowRight: "\u2192",
  ArrowUp: "\u2191",
  ArrowDown: "\u2193",
  ContextMenu: "Menu",
  PrintScreen: "PrtSc",
};

export function chordParts(chord: string): string[] {
  if (!chord) return [];
  const parts = chord.split("+");
  return parts.map((part) => KEY_LABELS[part] ?? part);
}

export function chordLabel(chord: string): string {
  return chordParts(chord).join(" ");
}

export function isTypingTarget(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  if (!element) return false;
  const tag = element.tagName?.toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select") return true;
  if (element.isContentEditable) return true;
  return Boolean(element.closest?.("input, textarea, select, [contenteditable='true']"));
}

export interface KeyMapEntry {
  action: string;
  chords: string[];
}

export function findAction(bindings: KeyMapEntry[], chord: string): string | null {
  for (const binding of bindings) {
    if (binding.chords.includes(chord)) return binding.action;
  }
  return null;
}

export function findConflicts(bindings: KeyMapEntry[]): Map<string, string[]> {
  const seen = new Map<string, string[]>();
  for (const binding of bindings) {
    for (const chord of binding.chords) {
      const list = seen.get(chord) ?? [];
      list.push(binding.action);
      seen.set(chord, list);
    }
  }
  const conflicts = new Map<string, string[]>();
  for (const [chord, actions] of seen) {
    if (actions.length > 1) conflicts.set(chord, actions);
  }
  return conflicts;
}

/// Which letter rows to offer when a chord cannot be captured (for example a
/// media key). Mostly a helper for the remapping UI.
export function isBindableChord(chord: string): boolean {
  if (!chord) return false;
  const parts = chord.split("+");
  if (parts.some((part) => !part)) return false;
  const key = parts[parts.length - 1];
  const modifiers = parts.slice(0, -1);
  if (modifiers.some((part) => !["Ctrl", "Shift", "Alt", "Meta"].includes(part))) return false;
  return key.length >= 1;
}
