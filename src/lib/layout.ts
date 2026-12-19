/**
 * A7 — Adjustable layout: dock position/opacity/size and thumbnail size.
 * Pure helpers: validation clamps untrusted values, serialization writes a
 * flat object suitable for the existing JSON settings store.
 */

export type DockPosition = "bottom" | "top";

export interface LayoutSettings {
  /** Where the floating dock sits. */
  dockPosition: DockPosition;
  /** Dock opacity, 0.35–1. */
  dockOpacity: number;
  /** Dock scale, 0.8–1.4. */
  dockSize: number;
  /** Timeline thumbnail height in px, 64–320. */
  thumbnailSize: number;
}

export const LAYOUT_LIMITS = {
  dockOpacity: { min: 0.35, max: 1, step: 0.05 },
  dockSize: { min: 0.8, max: 1.4, step: 0.05 },
  thumbnailSize: { min: 64, max: 320, step: 8 },
} as const;

export const DEFAULT_LAYOUT: LayoutSettings = {
  dockPosition: "bottom",
  dockOpacity: 1,
  dockSize: 1,
  thumbnailSize: 160,
};

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function finite(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

/** Snap a numeric layout value into its allowed band. */
export function validateLayoutValue(key: keyof typeof LAYOUT_LIMITS, value: unknown): number {
  const { min, max } = LAYOUT_LIMITS[key];
  return clamp(finite(value, DEFAULT_LAYOUT[key]), min, max);
}

/**
 * Normalise any partial/untrusted object into a complete LayoutSettings.
 * Unknown or invalid fields fall back to defaults; nothing throws.
 */
export function validateLayout(input: unknown): LayoutSettings {
  const raw = (input && typeof input === "object" ? input : {}) as Partial<LayoutSettings>;
  return {
    dockPosition: raw.dockPosition === "top" || raw.dockPosition === "bottom" ? raw.dockPosition : DEFAULT_LAYOUT.dockPosition,
    dockOpacity: validateLayoutValue("dockOpacity", raw.dockOpacity),
    dockSize: validateLayoutValue("dockSize", raw.dockSize),
    thumbnailSize: Math.round(validateLayoutValue("thumbnailSize", raw.thumbnailSize)),
  };
}

/** Serialize to a JSON-ready flat object (all fields present). */
export function serializeLayout(layout: LayoutSettings): Record<string, string | number> {
  const normal = validateLayout(layout);
  return {
    dockPosition: normal.dockPosition,
    dockOpacity: Number(normal.dockOpacity.toFixed(3)),
    dockSize: Number(normal.dockSize.toFixed(3)),
    thumbnailSize: normal.thumbnailSize,
  };
}

/** Parse a JSON string (or object) back into LayoutSettings. */
export function deserializeLayout(input: string | unknown): LayoutSettings {
  if (typeof input !== "string") return validateLayout(input);
  try {
    return validateLayout(JSON.parse(input));
  } catch {
    return { ...DEFAULT_LAYOUT };
  }
}

/** True when two layouts are equal after normalisation. */
export function layoutEquals(a: LayoutSettings, b: LayoutSettings): boolean {
  const left = validateLayout(a);
  const right = validateLayout(b);
  return (
    left.dockPosition === right.dockPosition &&
    left.dockOpacity === right.dockOpacity &&
    left.dockSize === right.dockSize &&
    left.thumbnailSize === right.thumbnailSize
  );
}
