import { describe, expect, it } from "vitest";
import { folderHolding, folderOf, samePath } from "./browse";

describe("folder comparison", () => {
  it("ignores case, slashes and a slash at the end", () => {
    expect(samePath("C:\\Media\\", "c:/media")).toBe(true);
    expect(samePath("C:\\", "C:")).toBe(true);
    expect(samePath("C:\\Media", "C:\\Media2")).toBe(false);
  });

  it("finds the tracked folder by whole names, the exact one first", () => {
    const folders = ["D:\\Films", "D:\\Films\\Series", "E:\\"];
    expect(folderHolding("d:\\films\\series", folders)).toBe("D:\\Films\\Series");
    expect(folderHolding("D:\\Films\\One.mkv", folders)).toBe("D:\\Films");
    expect(folderHolding("D:\\Films2", folders)).toBeUndefined();
    expect(folderHolding("E:\\Clips", folders)).toBe("E:\\");
  });

  it("gives the folder of a file", () => {
    expect(folderOf("C:\\A\\Same.mkv")).toBe("C:\\A");
    expect(folderOf("Q:\\Same.mkv")).toBe("Q:\\");
  });
});
