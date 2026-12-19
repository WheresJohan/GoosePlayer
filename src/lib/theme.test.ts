import { describe, expect, it } from "vitest";
import { ACCENTS, DARK_SURFACE, TOKENS, applyTheme, contrastRatio, onAccentColor, readableAccent, resolvedTheme } from "./theme";

describe("theme contrast", () => {
  it("keeps body text and muted text readable in both themes", () => {
    for (const theme of ["dark", "light"] as const) {
      expect(contrastRatio(TOKENS[theme].text, TOKENS[theme].bg)).toBeGreaterThanOrEqual(4.5);
      expect(contrastRatio(TOKENS[theme].muted, TOKENS[theme].bg)).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("keeps every accent readable on its background", () => {
    for (const accent of ACCENTS) {
      for (const theme of ["dark", "light"] as const) {
        const color = readableAccent(theme === "dark" ? accent.dark : accent.light, TOKENS[theme].bg);
        expect(contrastRatio(color, TOKENS[theme].bg), `${accent.name} on ${theme}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("keeps the accent readable on the dock and the toasts in both themes", () => {
    for (const accent of ACCENTS) {
      for (const theme of ["dark", "light"] as const) {
        // A saved accent stays when the theme changes, so try both variants.
        for (const stored of [accent.dark, accent.light]) {
          const root = document.createElement("div");
          applyTheme(root, theme, theme === "dark", stored);
          const color = root.style.getPropertyValue("--accent-on-dark");
          expect(contrastRatio(color, DARK_SURFACE), `${stored} on the dock, ${theme}`).toBeGreaterThanOrEqual(3);
          // `.toast` over a white picture.
          expect(contrastRatio(color, "#1f1f21"), `${stored} on a toast, ${theme}`).toBeGreaterThanOrEqual(4.5);
        }
      }
      expect(readableAccent(accent.dark, DARK_SURFACE, 3), `${accent.name} unchanged in dark`).toBe(accent.dark);
    }
  });

  it("puts readable text on the accent itself", () => {
    for (const accent of ACCENTS) {
      const onAccent = onAccentColor(accent.dark);
      expect(contrastRatio(onAccent, accent.dark)).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("nudges a custom accent instead of accepting an unreadable one", () => {
    const custom = "#333333";
    expect(contrastRatio(custom, TOKENS.dark.bg)).toBeLessThan(4.5);
    const adjusted = readableAccent(custom, TOKENS.dark.bg);
    expect(contrastRatio(adjusted, TOKENS.dark.bg)).toBeGreaterThanOrEqual(4.5);
  });

  it("resolves the system theme", () => {
    expect(resolvedTheme("system", true)).toBe("dark");
    expect(resolvedTheme("system", false)).toBe("light");
    expect(resolvedTheme("light", true)).toBe("light");
  });
});
