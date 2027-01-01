import { afterEach, expect, it, vi } from "vitest";
import { rememberSubtitle, savedSubtitleLang, subtitleChoice, subtitleKey } from "./subtitleMemory";
import { fileExtension } from "./types";

const a = subtitleKey("D:/a.mkv", "one");
const track = {
  type: "sub", id: 2, title: "Spanish", lang: "spa", codec: "subrip",
  external: false, default: false, selected: true,
};
const sub = { ...track, external: true, externalPath: "R:/Subs/Part #2.SRT" };
const sameDisk = async () => true;

afterEach(() => localStorage.clear());

it("keeps explicit off separate from old history, other files and other disks", async () => {
  rememberSubtitle(a, null);
  expect(await subtitleChoice(subtitleKey("d:\\A.mkv", "one"), [track], sameDisk)).toBe("no");
  expect(await subtitleChoice(subtitleKey("D:/a.mkv", "two"), [track], sameDisk)).toBeNull();
  expect(await subtitleChoice(subtitleKey("D:/b.mkv", "one"), [track], sameDisk)).toBeNull();
  localStorage.setItem(a, "{");
  expect(await subtitleChoice(a, [track], sameDisk)).toBeNull();
});

it("restores a matching embedded track even after renumbering, ignoring reused ids", async () => {
  rememberSubtitle(a, track);
  const changed = { ...track, lang: "fra" };
  expect(await subtitleChoice(a, [changed, { ...track, id: 4 }], sameDisk)).toBe(4);
  expect(await subtitleChoice(a, [changed], sameDisk)).toBeNull();
});

it("matches Windows casing and literal #, preserving the path when reopening the sidecar", async () => {
  rememberSubtitle(a, sub, "two");
  const loaded = { ...sub, id: 7, externalPath: "r:\\subs\\part #2.srt" };
  expect(await subtitleChoice(a, [loaded], sameDisk)).toBe(7);
  expect(await subtitleChoice(a, [track], sameDisk)).toBe(sub.externalPath);
  expect(fileExtension("https://example.org/part.srt?key=1#frag")).toBe("srt");
  rememberSubtitle(a, { ...sub, externalPath: "https://example.org/a.srt" }, "two");
  expect(await subtitleChoice(a, [], sameDisk)).toBeNull();
});

it("never selects or reopens a sidecar from another disk or an unverifiable record", async () => {
  const check = vi.fn(async () => false);
  rememberSubtitle(a, sub, "two");
  expect(await subtitleChoice(a, [sub], check)).toBeNull();
  expect(await subtitleChoice(a, [], check)).toBeNull();
  expect(check).toHaveBeenCalledWith(sub.externalPath, "two");
  check.mockRejectedValueOnce(Error("disconnected"));
  expect(await subtitleChoice(a, [], check)).toBeNull();
  rememberSubtitle(a, sub, null);
  expect(await subtitleChoice(a, [], sameDisk)).toBeNull();
  localStorage.setItem(a, JSON.stringify({ id: 2, external: true, path: sub.externalPath }));
  expect(await subtitleChoice(a, [sub], sameDisk)).toBeNull();
});

it("tells the stored language, and nothing for Off, an untagged track or a broken record", () => {
  expect(savedSubtitleLang(a)).toBeNull();
  rememberSubtitle(a, sub, "two");
  expect(savedSubtitleLang(a)).toBe("spa");
  rememberSubtitle(a, { ...track, lang: "" });
  expect(savedSubtitleLang(a)).toBeNull();
  rememberSubtitle(a, null);
  expect(savedSubtitleLang(a)).toBeNull();
  localStorage.setItem(a, "{");
  expect(savedSubtitleLang(a)).toBeNull();
});
