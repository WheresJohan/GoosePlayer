import { describe, expect, it } from "vitest";
import { HOST_SHOWN_LENGTH, showHost } from "./outsideHost";

describe("showHost", () => {
  it("shows a short host unchanged", () => {
    expect(showHost("example.com")).toBe("example.com");
    expect(showHost("")).toBe("");
  });

  it("shows a host that exactly fits unchanged", () => {
    const host = "b".repeat(52);
    expect(HOST_SHOWN_LENGTH).toBe(52);
    expect(showHost(host)).toBe(host);
  });

  it("shows the end of a long host behind a leading ellipsis", () => {
    const head = "a".repeat(110);
    const host = `${head}.example.invalid`;
    expect(host.length).toBe(126);
    const shown = showHost(host);
    expect(shown.length).toBeLessThanOrEqual(52);
    expect(shown.startsWith("…")).toBe(true);
    expect(shown).toBe(`…${host.slice(-51)}`);
    // The end that names the host is visible; the long middle is not.
    expect(shown.endsWith(".example.invalid")).toBe(true);
    expect(shown).not.toContain("a".repeat(60));
  });

  it("keeps the tail of a 117-character host", () => {
    const suffix = ".example.invalid";
    const host = `${"a".repeat(117 - suffix.length)}${suffix}`;
    expect(host.length).toBe(117);
    const shown = showHost(host);
    expect(shown.length).toBe(52);
    expect(shown.startsWith("…")).toBe(true);
    expect(shown.endsWith(".example.invalid")).toBe(true);
    expect(shown.slice(1)).toBe(host.slice(-51));
  });

  it("cuts one character over the limit", () => {
    const host = "c".repeat(53);
    expect(showHost(host)).toBe(`…${"c".repeat(51)}`);
  });
});
