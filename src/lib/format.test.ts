import { describe, expect, it } from "vitest";
import { formatPlaylistChannels, formatDelay, formatEntries, formatFps, formatTime, parseTimecode, restoreTarget } from "./format";

describe("formatTime", () => {
  it("shows minutes and seconds below an hour", () => {
    expect(formatTime(0)).toBe("0:00");
    expect(formatTime(65)).toBe("1:05");
    expect(formatTime(3599)).toBe("59:59");
  });

  it("adds hours above an hour", () => {
    expect(formatTime(3600)).toBe("1:00:00");
    expect(formatTime(3725)).toBe("1:02:05");
  });

  it("never shows negative or broken values as negative", () => {
    expect(formatTime(-5)).toBe("0:00");
    expect(formatTime(Number.NaN)).toBe("0:00");
  });
});

describe("parseTimecode", () => {
  it("reads hours, minutes and seconds", () => {
    expect(parseTimecode("1:23:45")).toBe(5025);
    expect(parseTimecode("12:34")).toBe(754);
    expect(parseTimecode("75")).toBe(75);
  });

  it("reads fractional seconds", () => {
    expect(parseTimecode("1:05.5")).toBe(65.5);
  });

  it("reads relative offsets", () => {
    expect(parseTimecode("+30", 100)).toBe(130);
    expect(parseTimecode("-15", 100)).toBe(85);
  });

  it("rejects impossible values", () => {
    expect(parseTimecode("1:75")).toBeNull();
    expect(parseTimecode("1:2:75")).toBeNull();
    expect(parseTimecode("abc")).toBeNull();
    expect(parseTimecode("")).toBeNull();
    expect(parseTimecode("+")).toBeNull();
  });

  it("clamps to the duration", () => {
    expect(parseTimecode("9999", 0, 120)).toBe(120);
    expect(parseTimecode("-50", 40, 120)).toBe(0);
  });
});

describe("formatDelay", () => {
  it("shows whole millisecond steps", () => {
    expect(formatDelay(0, 100)).toBe("0 ms");
    expect(formatDelay(0.1, 100)).toBe("+100 ms");
    expect(formatDelay(-0.05, 50)).toBe("-50 ms");
  });
});

describe("restoreTarget", () => {
  it("asks to go back when a decoder switch moved the paused file", () => {
    expect(restoreTarget(34, 41.667)).toBe(34);
    expect(restoreTarget(5, 8.333)).toBe(5);
  });

  it("leaves a position that did not move", () => {
    expect(restoreTarget(34, 34.05)).toBeNull();
    expect(restoreTarget(34, 34)).toBeNull();
  });

  it("does nothing without both positions", () => {
    expect(restoreTarget(null, 34)).toBeNull();
    expect(restoreTarget(34, null)).toBeNull();
    expect(restoreTarget(Number.NaN, 34)).toBeNull();
  });
});

describe("formatFps", () => {
  it("keeps the integer zeros of a high rate", () => {
    expect(formatFps(240)).toBe("240 fps");
    expect(formatFps(144)).toBe("144 fps");
    expect(formatFps(120)).toBe("120 fps");
    expect(formatFps(100)).toBe("100 fps");
  });

  it("trims only the zeros behind a decimal point", () => {
    expect(formatFps(74.964)).toBe("74.964 fps");
    expect(formatFps(59.94)).toBe("59.94 fps");
    expect(formatFps(60)).toBe("60 fps");
    expect(formatFps(23.976)).toBe("23.976 fps");
    expect(formatFps(24)).toBe("24 fps");
  });

  it("has no rate for a broken value", () => {
    expect(formatFps(null)).toBe("—");
    expect(formatFps(0)).toBe("—");
    expect(formatFps(Number.NaN)).toBe("—");
  });
});

describe("formatEntries", () => {
  it("uses the singular for one entry", () => {
    expect(formatEntries(1)).toBe("1 entry");
    expect(formatEntries(0)).toBe("0 entries");
    expect(formatEntries(2)).toBe("2 entries");
  });
});

describe("formatPlaylistChannels", () => {
  it("uses the singular for one channel", () => {
    expect(formatPlaylistChannels(1)).toBe("1 channel");
    expect(formatPlaylistChannels(0)).toBe("0 channels");
    expect(formatPlaylistChannels(3)).toBe("3 channels");
  });
});
