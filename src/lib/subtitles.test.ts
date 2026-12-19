import { describe, expect, it } from "vitest";
import {
  isPictureSubtitle,
  normalizeColor,
  subtitleProperties,
  subtitleTrackToRestore,
} from "./subtitles";

const style = {
  fontFamily: "Segoe UI",
  fontSize: 52,
  color: "#FFFFFF",
  borderSize: 2.5,
  borderColor: "#000000",
  shadowOffset: 0.5,
  position: 95,
  assOverride: false,
  bold: false,
};

describe("subtitle styling", () => {
  it("passes a full hex colour through", () => {
    expect(normalizeColor("#ff8800")).toBe("#FF8800");
  });

  it("expands a short hex colour", () => {
    expect(normalizeColor("#abc")).toBe("#AABBCC");
  });

  it("falls back when a colour is invalid", () => {
    expect(normalizeColor("red")).toBe("#FFFFFF");
    expect(normalizeColor("", "#000000")).toBe("#000000");
  });

  it("maps the style to mpv properties", () => {
    const properties = subtitleProperties(style);
    expect(properties["sub-font"]).toBe("Segoe UI");
    expect(properties["sub-font-size"]).toBe(52);
    expect(properties["sub-color"]).toBe("#FFFFFF");
    expect(properties["sub-border-size"]).toBe(2.5);
    expect(properties["sub-border-color"]).toBe("#000000");
    expect(properties["sub-shadow-offset"]).toBe(0.5);
    expect(properties["sub-pos"]).toBe(95);
    expect(properties["sub-ass-override"]).toBe("no");
    expect(properties["sub-bold"]).toBe("no");
  });

  it("forces a style only when the override is on", () => {
    expect(subtitleProperties({ ...style, assOverride: true })["sub-ass-override"]).toBe("force");
  });
});

describe("subtitle track memory", () => {
  const tracks = [{ id: 1 }, { id: 2 }];

  it("brings back the track that was on, not the first one", () => {
    expect(subtitleTrackToRestore(2, tracks)).toBe(2);
  });

  it("falls back to the first track when the old one is gone", () => {
    expect(subtitleTrackToRestore(9, tracks)).toBe(1);
    expect(subtitleTrackToRestore(null, tracks)).toBe(1);
  });

  it("returns nothing when the file has no subtitles", () => {
    expect(subtitleTrackToRestore(2, [])).toBeNull();
  });
});

describe("picture subtitle detection", () => {
  it("does not call cover art or a plain image a picture subtitle", () => {
    expect(isPictureSubtitle({ image: true, codec: "mjpeg" })).toBe(false);
    expect(isPictureSubtitle({ image: true, codec: "png" })).toBe(false);
    expect(isPictureSubtitle({ image: true })).toBe(false);
  });

  it("matches the three bitmap codecs whatever their case", () => {
    expect(isPictureSubtitle({ codec: "hdmv_pgs_subtitle" })).toBe(true);
    expect(isPictureSubtitle({ codec: "DVD_Subtitle" })).toBe(true);
    expect(isPictureSubtitle({ codec: "DVB_Subtitle" })).toBe(true);
  });
});
