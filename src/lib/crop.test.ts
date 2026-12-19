import { describe, expect, it } from "vitest";
import {
  aspectCrop,
  BBOX_FILTER,
  bboxRect,
  cropForNewFile,
  cropRect,
  cropToVideoCrop,
  isUsefulCrop,
} from "./crop";

describe("bbox filter", () => {
  it("converts to 8-bit before bbox so 10-bit bars are seen", () => {
    expect(BBOX_FILTER).toBe("@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24]");
  });
});

describe("cropRect", () => {
  it("builds the rect from mpv's four values read on Letterbox 239.mp4", () => {
    expect(cropRect(1280, 536, 0, 92)).toEqual({ width: 1280, height: 536, x: 0, y: 92 });
  });

  it("returns null when a value is missing", () => {
    expect(cropRect(null, 536, 0, 92)).toBeNull();
    expect(cropRect(1280, 536, null, 92)).toBeNull();
    expect(cropRect(1280, 536, 0, null)).toBeNull();
    expect(cropRect(0, 0, 0, 0)).toBeNull();
  });
});

describe("bboxRect", () => {
  it("takes the outer edge of the samples from Letterbox 239.mp4", () => {
    const box = { x: 0, y: 92, w: 1280, h: 536 };
    const samples = [box, box, box];
    expect(bboxRect(samples)).toEqual({ width: 1280, height: 536, x: 0, y: 92 });
  });

  it("keeps the widest box when one frame is dark", () => {
    const samples = [
      { x: 160, y: 152, w: 960, h: 416 },
      { x: 0, y: 92, w: 1280, h: 536 },
      { x: 0, y: 94, w: 1280, h: 534 },
    ];
    expect(bboxRect(samples)).toEqual({ width: 1280, height: 536, x: 0, y: 92 });
  });

  it("returns even numbers inside the outer box", () => {
    expect(bboxRect([{ x: 1, y: 91, w: 1277, h: 535 }])).toEqual({
      width: 1278,
      height: 536,
      x: 0,
      y: 90,
    });
  });

  it("returns null with no usable sample", () => {
    expect(bboxRect([])).toBeNull();
    expect(bboxRect([{ x: 0, y: 0, w: 0, h: 0 }])).toBeNull();
  });
});

describe("cropForNewFile", () => {
  it("drops a detected rectangle on the next file", () => {
    expect(cropForNewFile("1280x536+0+92")).toBe("none");
  });

  it("keeps a named aspect preset", () => {
    expect(cropForNewFile("16:9")).toBe("16:9");
    expect(cropForNewFile("none")).toBe("none");
  });
});

describe("crop helpers", () => {
  it("turns a rect into mpv's syntax", () => {
    expect(cropToVideoCrop({ width: 1920, height: 800, x: 0, y: 140 })).toBe("1920x800+0+140");
  });

  it("only accepts crops that actually remove something", () => {
    expect(isUsefulCrop({ width: 3840, height: 2160, x: 0, y: 0 }, 3840, 2160)).toBe(false);
    expect(isUsefulCrop({ width: 3840, height: 1600, x: 0, y: 280 }, 3840, 2160)).toBe(true);
  });
});

describe("aspectCrop", () => {
  it("crops a 4:3 frame to 16:9 from the top and bottom", () => {
    expect(aspectCrop("16:9", 1440, 1080)).toEqual({ width: 1440, height: 810, x: 0, y: 135 });
  });

  it("crops a 16:9 frame to 4:3 from the sides", () => {
    const rect = aspectCrop("4:3", 1920, 1080);
    expect(rect).not.toBeNull();
    expect(rect!.width).toBe(1440);
    expect(rect!.height).toBe(1080);
    expect(rect!.x).toBe(240);
  });

  it("does nothing when the aspect already matches", () => {
    expect(aspectCrop("16:9", 1920, 1080)).toEqual({ width: 1920, height: 1080, x: 0, y: 0 });
  });

  it("rejects unknown presets", () => {
    expect(aspectCrop("nonsense", 1920, 1080)).toBeNull();
  });
});
