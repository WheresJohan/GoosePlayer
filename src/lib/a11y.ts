/**
 * L6 — Accessibility basics.
 * Small Svelte actions + pure helpers: focus trap, roving tabindex,
 * contrast-safe class names. No external dependencies.
 */

const FOCUSABLE = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

export function focusableElements(node: HTMLElement): HTMLElement[] {
  return Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
    (element) => !element.hasAttribute("hidden") && element.getAttribute("aria-hidden") !== "true",
  );
}

/**
 * Svelte action that traps Tab within `node` and restores focus to the
 * previously active element on destroy. Uses `use:trapFocus` in components.
 */
export function trapFocus(node: HTMLElement): { destroy: () => void } {
  const previous = (typeof document !== "undefined" ? document.activeElement : null) as HTMLElement | null;

  const onKeydown = (event: KeyboardEvent) => {
    if (event.key !== "Tab") return;
    const items = focusableElements(node);
    if (items.length === 0) {
      event.preventDefault();
      node.focus();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement as HTMLElement | null;
    if (event.shiftKey && (active === first || !node.contains(active))) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && (active === last || !node.contains(active))) {
      event.preventDefault();
      first.focus();
    }
  };

  node.addEventListener("keydown", onKeydown);
  // Ensure focus lands inside so the trap engages immediately.
  queueMicrotask(() => {
    const first = focusableElements(node)[0] ?? node;
    if (!node.contains(document.activeElement)) first.focus();
  });

  return {
    destroy() {
      node.removeEventListener("keydown", onKeydown);
      previous?.focus?.();
    },
  };
}

/**
 * Roving tabindex state machine. Pass the current index and a key event;
 * returns the new index or null when the key was not handled.
 */
export function rovingMove(key: string, current: number, count: number, orientation: "horizontal" | "vertical" = "horizontal"): number | null {
  if (count <= 0) return null;
  const nextKey = orientation === "vertical" ? "ArrowDown" : "ArrowRight";
  const prevKey = orientation === "vertical" ? "ArrowUp" : "ArrowLeft";
  if (key === nextKey) return (current + 1) % count;
  if (key === prevKey) return (current - 1 + count) % count;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return null;
}

/** Roving tabindex attribute helper: 0 for the active item, -1 for the rest. */
export function rovingTabindex(index: number, active: number): 0 | -1 {
  return index === active ? 0 : -1;
}

/** Accessible label for a track option, e.g. "English · AAC". */
export function trackLabel(track: { title?: string; lang?: string; codec?: string; id: number }, fallback: string): string {
  const name = track.title || track.lang || `${fallback} ${track.id}`;
  return track.codec ? `${name} · ${track.codec}` : name;
}

/**
 * Contrast-safe class name suffix based on a luminance value (0–1).
 * Use `className: \`surface--\${contrastClass(luminance)}\`` so text colour
 * choices stay consistent between dark and light themes.
 */
export function contrastClass(luminance: number): "on-dark" | "on-light" {
  return luminance > 0.5 ? "on-light" : "on-dark";
}
