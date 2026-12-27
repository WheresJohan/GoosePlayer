import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(async () => undefined) }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: vi.fn(),
  observeProperties: vi.fn(),
}));

import { loadMedia, propText, setProp } from "./engine";

describe("mpv property values", () => {
  beforeEach(() => mocks.invoke.mockClear());

  it("sends numbers and flags as text so mpv accepts them", () => {
    expect(propText(2)).toBe("2");
    expect(propText(1.5)).toBe("1.5");
    expect(propText(true)).toBe("yes");
    expect(propText(false)).toBe("no");
    expect(propText("no")).toBe("no");
  });

  it("setProp hands Rust text, not a raw number or flag", async () => {
    await setProp("volume", 100);
    expect(mocks.invoke).toHaveBeenCalledWith("mpv_set_property", { name: "volume", value: "100" });
    await setProp("mute", true);
    expect(mocks.invoke).toHaveBeenLastCalledWith("mpv_set_property", { name: "mute", value: "yes" });
    await setProp("speed", 1.5);
    expect(mocks.invoke).toHaveBeenLastCalledWith("mpv_set_property", { name: "speed", value: "1.5" });
  });

  it("loadMedia sends the path, start time and attempt, never option text", async () => {
    await loadMedia("C:\\Media\\film.mkv");
    expect(mocks.invoke).toHaveBeenCalledWith("mpv_load", { path: "C:\\Media\\film.mkv", start: null, attempt: 0 });
    await loadMedia("https://example.com/x.m3u8", 12.5);
    expect(mocks.invoke).toHaveBeenLastCalledWith("mpv_load", {
      path: "https://example.com/x.m3u8",
      start: 12.5,
      attempt: 0,
    });
  });
});
