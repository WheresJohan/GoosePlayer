import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "./api";
import { player } from "./player.svelte";
import { rememberSubtitle, subtitleKey } from "./subtitleMemory";

const invoke = vi.hoisted(() => vi.fn(async (_command: string, _args?: unknown) => null));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const video = "C:/Films/Test.mkv";
const key = subtitleKey(video, "video-disk");
const sub = {
  id: 2, type: "sub", lang: "spa", title: "Spanish", codec: "subrip",
  external: true, selected: true, default: false, externalPath: "R:/Subtitles/Part #2.srt",
};
const internal = player as unknown as {
  onFileLoaded(): Promise<void>;
  playbackSession: number;
  restoreSubtitle(session: number): Promise<void>;
};

beforeEach(async () => {
  player.path = video;
  player.tracks = [];
  vi.spyOn(api, "sourceDisks").mockResolvedValue(["video-disk"]);
  await internal.onFileLoaded();
  invoke.mockClear();
});

afterEach(() => localStorage.clear());

it("binds a selected sidecar to its own disk before either adding or selecting it again", async () => {
  const disks = vi.mocked(api.sourceDisks).mockResolvedValue(["sub-disk"]);
  player.tracks = [sub];
  await player.setSubtitleTrack(sub.id);
  expect(disks).toHaveBeenCalledWith([sub.externalPath]);
  expect(JSON.parse(localStorage.getItem(key)!)).toMatchObject({ path: sub.externalPath, disk: "sub-disk" });
  invoke.mockClear();

  disks.mockResolvedValue(["other-disk"]);
  await internal.restoreSubtitle(internal.playbackSession);
  player.tracks = [{ ...sub, selected: false, id: 8, externalPath: sub.externalPath.toUpperCase() }];
  await internal.restoreSubtitle(internal.playbackSession);
  expect(invoke).not.toHaveBeenCalled();

  disks.mockResolvedValue(["sub-disk"]);
  await internal.restoreSubtitle(internal.playbackSession);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "8" });
  expect(invoke).not.toHaveBeenCalledWith("mpv_command", expect.anything());
  player.tracks = [];
  await internal.restoreSubtitle(internal.playbackSession);
  expect(invoke).toHaveBeenCalledWith("mpv_command", { name: "sub-add", args: [sub.externalPath, "select"] });
});

it.each(["restore", "save"])("a delayed disk check for %s cannot override a newer selection", async action => {
  rememberSubtitle(key, sub, "sub-disk");
  let resolve!: (value: string[]) => void;
  const pending = new Promise<string[]>(done => { resolve = done; });
  const disks = vi.mocked(api.sourceDisks).mockReturnValueOnce(pending);
  if (action === "save") player.tracks = [sub];
  const old = action === "restore" ? internal.restoreSubtitle(internal.playbackSession) : player.setSubtitleTrack(sub.id);
  await vi.waitFor(() => expect(disks).toHaveBeenCalledWith([sub.externalPath]));
  const latest = player.setSubtitleTrack("no");
  resolve(["sub-disk"]);
  await Promise.all([old, latest]);
  expect(invoke).not.toHaveBeenCalledWith("mpv_command", expect.anything());
  expect(localStorage.getItem(key)).toBe('"off"');
});

it("does not add the old subtitle to a new playback session", async () => {
  rememberSubtitle(key, sub, "sub-disk");
  const disks = vi.mocked(api.sourceDisks).mockResolvedValue(["sub-disk"]);
  const restoring = internal.restoreSubtitle(internal.playbackSession);
  expect(disks).toHaveBeenCalledWith([sub.externalPath]);
  internal.playbackSession++;
  await restoring;
  expect(invoke).not.toHaveBeenCalled();
});
