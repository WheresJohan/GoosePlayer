import { describe, expect, it } from "vitest";
import { formatDelay, formatTime, parseTimecode } from "./format";

describe("formatTime", () => {
  it("shows minutes and seconds", () => {
    expect(formatTime(0)).toBe("0:00");
    expect(formatTime(65)).toBe("1:05");
    expect(formatTime(59.9)).toBe("0:59");
  });

  it("adds hours only when needed", () => {
    expect(formatTime(3725)).toBe("1:02:05");
    expect(formatTime(-4)).toBe("0:00");
  });

  it("formats delays in milliseconds", () => {
    expect(formatDelay(0.1, 100)).toBe("+100 ms");
    expect(formatDelay(-0.05, 50)).toBe("-50 ms");
    expect(formatDelay(0, 50)).toBe("0 ms");
  });
});

describe("parseTimecode", () => {
  it("accepts seconds, mm:ss and hh:mm:ss", () => {
    expect(parseTimecode("90", 0, 600)).toBe(90);
    expect(parseTimecode("1:30", 0, 600)).toBe(90);
    expect(parseTimecode("01:02:03", 0, 10_000)).toBe(3723);
  });

  it("accepts relative jumps", () => {
    expect(parseTimecode("+30", 100, 600)).toBe(130);
    expect(parseTimecode("-30", 100, 600)).toBe(70);
    expect(parseTimecode("-300", 100, 600)).toBe(0);
  });

  it("clamps to the duration", () => {
    expect(parseTimecode("999", 0, 120)).toBe(120);
  });

  it("refuses nonsense", () => {
    expect(parseTimecode("", 0, 100)).toBeNull();
    expect(parseTimecode("abc", 0, 100)).toBeNull();
    expect(parseTimecode("1:75", 0, 100)).toBeNull();
    expect(parseTimecode("1:2:3:4", 0, 100)).toBeNull();
  });
});
