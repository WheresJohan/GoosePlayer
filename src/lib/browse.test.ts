import { describe, expect, it } from "vitest";
import { crumbs, formatSize, formatWhen, kindLabel, rowLabel } from "./browse";

describe("crumbs", () => {
  it("splits a drive path into clickable parts", () => {
    expect(crumbs("C:\\Users\\example\\Videos")).toEqual([
      { label: "C:\\", path: "C:\\" },
      { label: "Users", path: "C:\\Users" },
      { label: "example", path: "C:\\Users\\example" },
      { label: "Videos", path: "C:\\Users\\example\\Videos" },
    ]);
  });

  it("keeps a share's root as one part", () => {
    expect(crumbs("\\\\NAS\\Films\\2020")).toEqual([
      { label: "\\\\NAS\\Films", path: "\\\\NAS\\Films\\" },
      { label: "2020", path: "\\\\NAS\\Films\\2020" },
    ]);
  });

  it("answers an empty list for an empty path", () => {
    expect(crumbs("")).toEqual([]);
    expect(crumbs("relative\\folder")).toEqual([]);
  });

  it("handles a drive root and forward slashes", () => {
    expect(crumbs("D:\\")).toEqual([{ label: "D:\\", path: "D:\\" }]);
    expect(crumbs("D:/Clips")).toEqual([
      { label: "D:\\", path: "D:\\" },
      { label: "Clips", path: "D:\\Clips" },
    ]);
  });
});

describe("sizes and dates", () => {
  it("writes a size the way the list shows it", () => {
    expect(formatSize(0)).toBe("");
    expect(formatSize(900)).toBe("900 B");
    expect(formatSize(1024)).toBe("1.0 KB");
    expect(formatSize(4.2 * 1024 * 1024)).toBe("4.2 MB");
    expect(formatSize(15 * 1024 * 1024 * 1024)).toBe("15 GB");
  });

  it("writes a date, and nothing for zero", () => {
    expect(formatWhen(0)).toBe("");
    const text = formatWhen(Date.UTC(2026, 11, 7, 10, 30));
    expect(text).toMatch(/^2026-12-07 \d\d:\d\d$/);
  });
});

describe("labels", () => {
  it("names each kind", () => {
    expect(kindLabel("folder")).toBe("Folder");
    expect(kindLabel("playlist")).toBe("Playlist");
    expect(kindLabel("media")).toBe("Media");
  });

  it("puts the size in a row's label only when there is one", () => {
    expect(rowLabel({ name: "clip.mkv", kind: "media", size: 1024 * 1024 })).toBe(
      "clip.mkv (Media, 1.0 MB)",
    );
    expect(rowLabel({ name: "Shows", kind: "folder", size: 0 })).toBe("Shows (Folder)");
  });
});
