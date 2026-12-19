import type { ThemeMode } from "./types";

export type ResolvedTheme = "dark" | "light";

export interface ThemeTokens {
  bg: string;
  panel: string;
  panel2: string;
  text: string;
  muted: string;
  line: string;
  danger: string;
  ok: string;
}

export const TOKENS: Record<ResolvedTheme, ThemeTokens> = {
  dark: {
    bg: "#0b0b0c",
    panel: "#161618",
    panel2: "#202024",
    text: "#f4f4f5",
    muted: "#a7a7b0",
    line: "rgba(255,255,255,0.14)",
    danger: "#ff8a8a",
    ok: "#7fe0a8",
  },
  light: {
    bg: "#f6f5f2",
    panel: "#ffffff",
    panel2: "#efece6",
    text: "#17171a",
    muted: "#55555e",
    line: "rgba(0,0,0,0.14)",
    danger: "#b3261e",
    ok: "#1f7a4f",
  },
};

export const ACCENTS: { name: string; dark: string; light: string }[] = [
  { name: "Amber", dark: "#f5b45c", light: "#9a5a12" },
  { name: "Coral", dark: "#ff8a7a", light: "#a8322a" },
  { name: "Sky", dark: "#7cc4ff", light: "#0b5f9e" },
  { name: "Mint", dark: "#6fd6a8", light: "#0b6b4a" },
  { name: "Violet", dark: "#b79cff", light: "#5b3ba8" },
];

/** The dock and the toasts are dark in both themes. This is the dock (`--glass`) over a white picture, the lightest case. */
export const DARK_SURFACE = "#4d4d4e";

function clamp(value: number, min = 0, max = 255): number {
  return Math.min(max, Math.max(min, value));
}

export function parseHex(hex: string): [number, number, number] | null {
  const text = hex.trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{3}$/.test(text)) {
    return [
      parseInt(text[0] + text[0], 16),
      parseInt(text[1] + text[1], 16),
      parseInt(text[2] + text[2], 16),
    ];
  }
  if (/^[0-9a-fA-F]{6}$/.test(text)) {
    return [
      parseInt(text.slice(0, 2), 16),
      parseInt(text.slice(2, 4), 16),
      parseInt(text.slice(4, 6), 16),
    ];
  }
  return null;
}

export function toHex(rgb: [number, number, number]): string {
  const part = (value: number) => clamp(Math.round(value)).toString(16).padStart(2, "0");
  return `#${part(rgb[0])}${part(rgb[1])}${part(rgb[2])}`;
}

export function mix(hex: string, target: string, amount: number): string {
  const a = parseHex(hex);
  const b = parseHex(target);
  if (!a || !b) return hex;
  const t = Math.min(1, Math.max(0, amount));
  return toHex([
    a[0] + (b[0] - a[0]) * t,
    a[1] + (b[1] - a[1]) * t,
    a[2] + (b[2] - a[2]) * t,
  ]);
}

function channelLuminance(value: number): number {
  const v = value / 255;
  return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
}

export function luminance(hex: string): number {
  const rgb = parseHex(hex);
  if (!rgb) return 0;
  return (
    0.2126 * channelLuminance(rgb[0]) +
    0.7152 * channelLuminance(rgb[1]) +
    0.0722 * channelLuminance(rgb[2])
  );
}

export function contrastRatio(a: string, b: string): number {
  const la = luminance(a);
  const lb = luminance(b);
  const lighter = Math.max(la, lb);
  const darker = Math.min(la, lb);
  return (lighter + 0.05) / (darker + 0.05);
}

/**
 * Adjust a user accent until it reads at 4.5:1 on the theme background.
 * Custom accents stay recognisable; they just move toward black or white.
 */
export function readableAccent(accent: string, background: string, minRatio = 4.5): string {
  const parsed = parseHex(accent);
  let current = parsed ? toHex(parsed) : "#f5b45c";
  if (contrastRatio(current, background) >= minRatio) {
    return current;
  }
  const toward = luminance(background) > 0.5 ? "#000000" : "#ffffff";
  for (let step = 1; step <= 20; step += 1) {
    current = mix(accent, toward, step * 0.05);
    if (contrastRatio(current, background) >= minRatio) {
      return current;
    }
  }
  return luminance(background) > 0.5 ? "#000000" : "#ffffff";
}

export function onAccentColor(accent: string): string {
  const white = contrastRatio(accent, "#ffffff");
  const black = contrastRatio(accent, "#111111");
  return white >= black ? "#ffffff" : "#111111";
}

export function resolvedTheme(mode: ThemeMode, systemDark: boolean): ResolvedTheme {
  if (mode === "system") return systemDark ? "dark" : "light";
  return mode;
}

export interface AppliedTheme {
  theme: ResolvedTheme;
  accent: string;
}

export function applyTheme(
  root: HTMLElement,
  mode: ThemeMode,
  systemDark: boolean,
  accent: string,
): AppliedTheme {
  const theme = resolvedTheme(mode, systemDark);
  const tokens = TOKENS[theme];
  const safeAccent = readableAccent(accent, tokens.bg);
  const style = root.style;
  style.setProperty("--bg", tokens.bg);
  style.setProperty("--panel", tokens.panel);
  style.setProperty("--panel-2", tokens.panel2);
  style.setProperty("--text", tokens.text);
  style.setProperty("--muted", tokens.muted);
  style.setProperty("--line", tokens.line);
  style.setProperty("--danger", tokens.danger);
  style.setProperty("--ok", tokens.ok);
  style.setProperty("--accent", safeAccent);
  style.setProperty("--accent-strong", mix(safeAccent, "#ffffff", theme === "dark" ? 0.18 : 0.1));
  style.setProperty("--accent-soft", mix(safeAccent, tokens.bg, 0.78));
  style.setProperty("--accent-on-dark", readableAccent(accent, DARK_SURFACE, 3));
  style.setProperty("--on-accent", onAccentColor(safeAccent));
  style.setProperty("--focus", safeAccent);
  root.dataset.theme = theme;
  root.style.colorScheme = theme;
  return { theme, accent: safeAccent };
}
