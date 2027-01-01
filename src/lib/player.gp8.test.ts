import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { player } from "./player.svelte";
import { rememberSubtitle, subtitleKey } from "./subtitleMemory";
import { wheelStep } from "./gestures";
import { DEFAULT_SETTINGS } from "./types";

const invoke = vi.hoisted(() => vi.fn(async (_command: string, _args?: unknown) => null));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setTitle: async () => {} }) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

it("inverts both timeline directions without changing the regular wheel step", () => {
  expect(DEFAULT_SETTINGS.invertTimelineWheel).toBe(false);
  expect([-120, 0, 120].map(delta => wheelStep(delta))).toEqual([1, 0, -1]);
  expect([-120, 0, 120].map(delta => wheelStep(delta, true))).toEqual([-1, 0, 1]);
});

const track = {
  id: 7, type: "sub", lang: "eng", title: "B", codec: "subrip",
  external: false, selected: false, default: false, externalPath: "",
};
const internal = player as unknown as {
  playbackSession: number;
  subtitleStorageKey: string;
  restoreSubtitle(session: number): Promise<void>;
  resetTimingForNewFile(): Promise<void>;
  onFileLoaded(): Promise<void>;
  ytJob: string | null;
};

beforeEach(() => {
  invoke.mockImplementation(async () => null);
  player.queue = ["A", "B", "C"].map(name => ({ name, path: "C:/" + name + ".mkv", duration: null }));
  player.queueIndex = 0;
  player.path = player.queue[0].path;
  player.tracks = [{ ...track, title: "A", id: 2, selected: true, external: true, externalPath: "C:/A.srt" }];
});

afterEach(async () => {
  await player.goHome();
  localStorage.clear();
});

async function restore(tracks = [track]) {
  player.loading = false;
  player.tracks = tracks;
  internal.subtitleStorageKey = subtitleKey(player.path!, null);
  invoke.mockClear();
  await internal.restoreSubtitle(internal.playbackSession);
}

it("Next overrides saved Off for this session only and never copies the prior sidecar", async () => {
  const key = subtitleKey(player.queue[1].path, null);
  rememberSubtitle(key, null);
  await player.nextFile();
  expect(player.queueIndex).toBe(1);
  await restore();
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "7" });
  expect(invoke).not.toHaveBeenCalledWith("mpv_command", expect.anything());
  expect(localStorage.getItem(key)).toBe('"off"');
  await player.playQueueIndex(1);
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "no" });
});

it("carries through a missing track without sending an invalid selection", async () => {
  await player.playNextNow();
  await restore([]);
  expect(invoke).not.toHaveBeenCalled();
  await player.nextFile();
  await restore();
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "7" });
});

it("manual Off suppresses a destination default without overwriting its preference", async () => {
  const key = subtitleKey(player.queue[1].path, null);
  rememberSubtitle(key, track);
  const saved = localStorage.getItem(key);
  await player.setSubtitleTrack("no");
  await player.nextFile();
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "no" });
  expect(localStorage.getItem(key)).toBe(saved);
});

const spanish = { ...track, id: 1, lang: "spa", title: "Spanish" };
const english = { ...track, id: 2, title: "English" };

it("Previous carries Off, and Next back keeps it", async () => {
  await player.nextFile();
  await player.setSubtitleTrack("no");
  await player.prevFile();
  expect(player.queueIndex).toBe(0);
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "no" });
  await player.nextFile();
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "no" });
  expect(invoke).not.toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "7" });
});

it("carries the picked language, also past a file without subtitles", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  await restore([]);
  await player.nextFile();
  await restore([spanish, { ...english, id: 3 }]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "3" });
});

it("falls back to the first track when the language is missing", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  await restore([spanish, { ...track, lang: "fre" }]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "1" });
});

it.each([["no", "no"], [2, "3"]] as const)("Next during a pending switch to %s still carries it", async (id, value) => {
  player.tracks = [{ ...spanish, selected: true }, english];
  let finish!: () => void;
  invoke.mockImplementationOnce(() => new Promise<null>(done => { finish = () => done(null); }));
  const switching = player.setSubtitleTrack(id);
  await player.nextFile();
  finish();
  await switching;
  await restore([{ ...spanish, selected: id === "no" }, { ...english, id: 3 }]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value });
});

it("a failed switch to Off does not turn subtitles off in the next file", async () => {
  invoke.mockRejectedValueOnce(new Error("refused"));
  player.tracks = [{ ...track, selected: true }];
  await player.setSubtitleTrack("no");
  player.tracks = [{ ...track, selected: true }];
  await player.nextFile();
  await restore();
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value: "7" });
});

it.each([["no", "no"], [2, "2"]] as const)("a quality change keeps the subtitle choice %s", async (id, value) => {
  await player.nextFile();
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(id);
  internal.ytJob = "job";
  await player.setYtHeight(720);
  await restore([{ ...spanish, selected: id === "no" }, english]);
  expect(invoke).toHaveBeenCalledWith("mpv_set_property", { name: "sid", value });
});

const sid = (value: string) => ["mpv_set_property", { name: "sid", value }] as const;
const japanese = { ...track, id: 1, lang: "jpn", title: "Japanese", default: true };

/** Answers the track-list reads, so refreshTracks sees these tracks. */
function engineTracks(tracks: (typeof track)[]) {
  invoke.mockImplementation((async (_command: string, args?: { name?: string }) => {
    const [list, index, field] = args?.name?.split("/") ?? [];
    if (list !== "track-list") return null;
    if (index === "count") return tracks.length;
    return tracks[Number(index)]?.[(field === "external-filename" ? "externalPath" : field) as keyof typeof track] ?? null;
  }) as never);
}

it("the carried language beats a track mpv selected itself", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  await restore([{ ...japanese, selected: true }, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

it("keeps mpv's own pick when it has the carried language or nothing has it", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  await restore([english, { ...english, id: 3, selected: true }]);
  expect(invoke).not.toHaveBeenCalled();
  await restore([spanish, { ...japanese, id: 4, selected: true }]);
  expect(invoke).not.toHaveBeenCalled();
});

it("a fallback track does not replace the picked language", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  engineTracks([{ ...spanish, selected: true }]);
  await restore([spanish]);
  expect(invoke).toHaveBeenCalledWith(...sid("1"));
  expect(player.selectedSubtitle?.lang).toBe("spa");
  invoke.mockImplementation(async () => null);
  await player.nextFile();
  await restore([spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

it("the language of a visible track nobody picked does not beat mpv's own pick", async () => {
  await player.nextFile();
  await restore([{ ...japanese, selected: true }, english]);
  expect(invoke).not.toHaveBeenCalled();
  await restore([spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("1"));
});

it("carries the language of an added subtitle", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  engineTracks([{ ...spanish, id: 5, external: true, selected: true }]);
  await player.rememberAddedSubtitle(player.path!);
  invoke.mockImplementation(async () => null);
  await player.nextFile();
  await restore([english, { ...spanish, id: 6 }]);
  expect(invoke).toHaveBeenCalledWith(...sid("6"));
});

it("Off picked while the next file loads is kept", async () => {
  await player.nextFile();
  await player.setSubtitleTrack("no");
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
  await player.nextFile();
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
});

/** Starts a switch whose write stays pending until the returned call refuses it. */
function pendingSwitch(id: number | "no") {
  let refuse!: () => void;
  invoke.mockImplementationOnce(() => new Promise<null>((_, fail) => { refuse = () => fail(new Error("refused")); }));
  const switching = player.setSubtitleTrack(id);
  return async () => { refuse(); await switching; };
}

it("a switch to Off that fails after Next is not carried, even over a saved Off", async () => {
  rememberSubtitle(subtitleKey(player.queue[1].path, null), null);
  const refuse = pendingSwitch("no");
  await player.nextFile();
  await refuse();
  await restore([spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("1"));
});

it("a late failure does not undo a newer choice in the next file", async () => {
  const refuse = pendingSwitch("no");
  await player.nextFile();
  await player.setSubtitleTrack("no");
  await refuse();
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
});

it.each([false, true])("a failed language switch keeps the previous language (Next while pending: %s)", async (pending) => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  player.tracks = [spanish, { ...english, selected: true }];
  const refuse = pendingSwitch(1);
  if (pending) await player.nextFile();
  await refuse();
  if (!pending) await player.nextFile();
  await restore([spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

it("Next while a direct open is still starting ignores the old file's tracks", async () => {
  rememberSubtitle(subtitleKey(player.queue[1].path, null), null);
  let flushed!: () => void;
  invoke.mockImplementation((async (command: string) => {
    if (command === "flush_resume") await new Promise<void>(done => { flushed = done; });
    return null;
  }) as never);
  const direct = player.playQueueIndex(2);
  await vi.waitFor(() => expect(flushed).toBeTypeOf("function"));
  invoke.mockImplementation(async () => null);
  await player.nextFile();
  flushed();
  await direct;
  expect(player.queueIndex).toBe(1);
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
});

it("toggling a fallback track off and on keeps the picked language", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  player.loading = false;
  player.tracks = [{ ...spanish, selected: true }];
  engineTracks([spanish]);
  await player.toggleSubtitles();
  expect(player.selectedSubtitle).toBeNull();
  await player.toggleSubtitles();
  expect(invoke).toHaveBeenCalledWith(...sid("1"));
  invoke.mockImplementation(async () => null);
  await player.nextFile();
  await restore([spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

it("an explicit pick of a fallback track does replace the language", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  player.tracks = [spanish];
  await player.setSubtitleTrack(1);
  await player.nextFile();
  await restore([english, { ...spanish, id: 3 }]);
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
});

it("a carried Off writes nothing when no subtitle is showing", async () => {
  await player.setSubtitleTrack("no");
  await player.nextFile();
  await restore([spanish, english]);
  expect(invoke).not.toHaveBeenCalled();
});

/** Opens C directly over a saved Off after `stale` ran, then Next's inheritance on D. */
async function directThenNext(stale: () => Promise<void>) {
  player.queue = [...player.queue, { name: "D", path: "C:/D.mkv", duration: null }];
  rememberSubtitle(subtitleKey("C:/D.mkv", null), null);
  await player.playQueueIndex(2);
  engineTracks([{ ...english, selected: true }]); // mpv still has the old file
  await stale();
  invoke.mockImplementation(async () => null);
  await player.nextFile();
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
}

it("a refused switch from the old file does not list its tracks in the new one", async () => {
  const refuse = pendingSwitch("no");
  await directThenNext(refuse);
});

it("an audio switch from the old file does not list its tracks in the new one", async () => {
  const switching = player.setAudioTrack(1);
  await directThenNext(() => switching);
});

it("the old file's wait for its tracks does not list them in the new one", async () => {
  player.tracks = [english];
  const waiting = internal.resetTimingForNewFile();
  await new Promise(done => setTimeout(done)); // into the wait
  await directThenNext(() => waiting);
});

it("a subtitle added to the old file does not count for a file opened during the read", async () => {
  engineTracks([{ ...english, external: true, selected: true }]);
  let flushed!: () => void;
  const read = invoke.getMockImplementation()!;
  invoke.mockImplementation((async (command: string, args?: unknown) => {
    if (command === "flush_resume") await new Promise<void>(done => { flushed = done; });
    return read(command, args);
  }) as never);
  const direct = player.playQueueIndex(1);
  await vi.waitFor(() => expect(flushed).toBeTypeOf("function"));
  const added = player.rememberAddedSubtitle("C:/A.mkv");
  flushed();
  await Promise.all([added, direct]);
  expect(player.selectedSubtitle).toBeNull();
  invoke.mockImplementation(async () => null);
  rememberSubtitle(subtitleKey("C:/C.mkv", null), null);
  await player.nextFile();
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
});

it("a refused switch from before a direct open does not undo what its Next carried", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack("no");
  player.tracks = [spanish, english];
  const refuse = pendingSwitch(2);
  await player.playQueueIndex(1);
  player.tracks = [{ ...track, selected: true }];
  await player.nextFile();
  await refuse();
  await restore([track]);
  expect(invoke).toHaveBeenCalledWith(...sid("7"));
});

/** Next, then the restore of a file that has these tracks and this saved choice. */
async function nextWithSaved(saved: typeof track | null, tracks: (typeof track)[]) {
  rememberSubtitle(subtitleKey(player.queue[player.queueIndex + 1].path, null), saved);
  await player.nextFile();
  await restore(tracks);
}

it.each([false, true])("a saved track counts as a pick (already selected: %s)", async (selected) => {
  rememberSubtitle(subtitleKey(player.queue[1].path, null), spanish);
  await player.playQueueIndex(1);
  await restore([{ ...spanish, selected }, english]);
  await player.nextFile();
  await restore([{ ...english, selected: true }, { ...spanish, id: 3 }]);
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
});

it("a saved sidecar counts as a pick once mpv tells its language", async () => {
  const sidecar = { ...spanish, id: 5, external: true, externalPath: "C:/B.srt" };
  rememberSubtitle(subtitleKey(player.queue[1].path, null), sidecar, "disk");
  vi.spyOn(player as unknown as { onSameDisk(): Promise<boolean> }, "onSameDisk").mockResolvedValueOnce(true);
  await player.playQueueIndex(1);
  engineTracks([english, { ...sidecar, selected: true }]);
  await restore([english]);
  expect(invoke).toHaveBeenCalledWith("mpv_command", { name: "sub-add", args: ["C:/B.srt", "select"] });
  invoke.mockImplementation(async () => null);
  await player.nextFile();
  await restore([{ ...english, selected: true }, { ...spanish, id: 3 }]);
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
});

it.each([false, true])("a saved Off counts as Off for the next file (already off: %s)", async (off) => {
  rememberSubtitle(subtitleKey(player.queue[1].path, null), null);
  await player.playQueueIndex(1);
  await restore([{ ...spanish, selected: !off }]);
  await player.nextFile();
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
});

it("a saved track that mpv refuses is not a pick", async () => {
  rememberSubtitle(subtitleKey(player.queue[1].path, null), spanish);
  await player.playQueueIndex(1);
  player.tracks = [spanish, { ...english, selected: true }];
  internal.subtitleStorageKey = subtitleKey(player.path!, null);
  invoke.mockRejectedValueOnce(new Error("refused"));
  await internal.restoreSubtitle(internal.playbackSession);
  await player.nextFile();
  await restore([{ ...english, selected: true }, spanish]);
  expect(invoke).not.toHaveBeenCalled();
});

it.each([["track", spanish], ["Off", null]] as const)("the carried language beats a saved %s and leaves it stored", async (_name, saved) => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  const key = subtitleKey(player.queue[1].path, null);
  rememberSubtitle(key, saved);
  const stored = localStorage.getItem(key);
  await nextWithSaved(saved, [{ ...spanish, selected: true }, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
  expect(localStorage.getItem(key)).toBe(stored);
  await player.playQueueIndex(1);
  await restore([spanish, { ...english, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid(saved ? "1" : "no"));
});

it("a saved track shows when the carried language is missing, and does not replace it", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await nextWithSaved(spanish, [japanese, { ...spanish, id: 3 }]);
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
  await nextWithSaved(null, [spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

it("of two tracks in the carried language the saved one wins", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  const forced = { ...english, id: 3, title: "Forced" };
  await nextWithSaved(forced, [{ ...english, selected: true }, forced]);
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
});

it("a toggle refused after Next keeps the language of the next file's saved track", async () => {
  player.tracks = [track];
  let refuse!: () => void;
  invoke.mockImplementationOnce(() => new Promise<null>((_, fail) => { refuse = () => fail(new Error("refused")); }));
  const toggling = player.toggleSubtitles();
  await nextWithSaved(spanish, [spanish, english]);
  player.tracks = [{ ...spanish, selected: true }, english];
  refuse();
  await toggling;
  await player.nextFile();
  await restore([{ ...english, selected: true }, { ...spanish, id: 3 }]);
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
});

it("toggling on prefers the picked language over the first track", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.setSubtitleTrack("no");
  await player.nextFile();
  player.tracks = [spanish, { ...english, id: 3 }];
  invoke.mockClear();
  await player.toggleSubtitles();
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
});

it.each(["toggle", "menu"])("toggling on brings back the last track of this file before the picked language (Off by %s)", async (by) => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  player.loading = false;
  // An older toggle of another track must not win either.
  player.tracks = [{ ...japanese, id: 4, selected: true }, english, spanish];
  await player.toggleSubtitles();
  player.tracks = [{ ...spanish, selected: true }, english, { ...japanese, id: 4 }];
  engineTracks([spanish, english, { ...japanese, id: 4 }]);
  await (by === "toggle" ? player.toggleSubtitles() : player.setSubtitleTrack("no"));
  invoke.mockClear();
  await player.toggleSubtitles();
  expect(invoke).toHaveBeenCalledWith(...sid("1"));
});

/** Runs `act` while a start of B still flushes the old file's position. */
async function duringFlush(start: () => Promise<unknown>, act: () => Promise<unknown>) {
  let flushed!: () => void;
  const read = invoke.getMockImplementation()!;
  invoke.mockImplementation((async (command: string, args?: unknown) => {
    if (command === "flush_resume") await new Promise<void>(done => { flushed = done; });
    return read(command, args);
  }) as never);
  const starting = start();
  await vi.waitFor(() => expect(flushed).toBeTypeOf("function"));
  await act();
  flushed();
  await starting;
  invoke.mockImplementation(async () => null);
}

it("Off picked right after Next is not saved for the old file", async () => {
  const key = subtitleKey(player.path!, null);
  internal.subtitleStorageKey = key;
  rememberSubtitle(key, track);
  const stored = localStorage.getItem(key);
  await duringFlush(() => player.nextFile(), () => player.setSubtitleTrack("no"));
  expect(localStorage.getItem(key)).toBe(stored);
});

it("a subtitle added to the old file while a direct open starts does not count for the new one", async () => {
  engineTracks([{ ...english, external: true, selected: true }]);
  await duringFlush(() => player.playQueueIndex(1), () => player.rememberAddedSubtitle("C:/A.mkv"));
  rememberSubtitle(subtitleKey(player.path!, null), null);
  await restore([{ ...track, selected: true }]);
  expect(invoke).toHaveBeenCalledWith(...sid("no"));
});

const untagged = { ...track, id: 4, lang: "", title: "Untagged" };

it.each(["pick", "added", "refused", "saved"])("a track without a language tag keeps the carried language (%s)", async (how) => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  await player.nextFile();
  player.tracks = [spanish, untagged];
  if (how === "refused") invoke.mockRejectedValueOnce(new Error("refused"));
  if (how === "saved") {
    rememberSubtitle(subtitleKey(player.path!, null), untagged);
    await restore([spanish, untagged]);
    expect(invoke).toHaveBeenCalledWith(...sid("4"));
  } else if (how === "added") {
    engineTracks([{ ...untagged, external: true, selected: true }]);
    await player.rememberAddedSubtitle(player.path!);
    invoke.mockImplementation(async () => null);
  } else await player.setSubtitleTrack(4);
  await nextWithSaved(null, [spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

it("an untagged pick alone still carries that subtitles are on", async () => {
  player.tracks = [untagged];
  await player.setSubtitleTrack(4);
  await nextWithSaved(null, [spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("1"));
});

it("a late load event of the old file does not hand its saved Off to a direct open", async () => {
  vi.spyOn(player as unknown as { diskOf(): Promise<string | null> }, "diskOf").mockResolvedValueOnce(null);
  rememberSubtitle(subtitleKey(player.path!, null), null);
  await duringFlush(() => player.playQueueIndex(1), () => internal.onFileLoaded());
  await restore([{ ...track, selected: true }]);
  expect(invoke).not.toHaveBeenCalled();
});

it("a language switch refused during the disk check of a saved sidecar is not used", async () => {
  player.tracks = [spanish, english];
  await player.setSubtitleTrack(2);
  player.tracks = [spanish, { ...english, selected: true }];
  const refuse = pendingSwitch(1);
  const sidecar = { ...track, id: 5, lang: "fre", external: true, externalPath: "C:/B.srt" };
  rememberSubtitle(subtitleKey(player.queue[1].path, null), sidecar, "disk");
  await player.nextFile();
  vi.spyOn(player as unknown as { onSameDisk(): Promise<boolean> }, "onSameDisk")
    .mockImplementationOnce(async () => { await refuse(); return true; });
  await restore([spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

/** Off in A, then Next to B, which has this saved choice and these tracks. */
async function carriedOff(saved: typeof track, tracks: (typeof track)[], lang?: string) {
  const key = subtitleKey(player.queue[1].path, null);
  if (lang) {
    player.tracks = [{ ...track, id: 9, lang }];
    await player.setSubtitleTrack(9);
  }
  await player.setSubtitleTrack("no");
  rememberSubtitle(key, saved, saved.external ? "disk" : null);
  const stored = localStorage.getItem(key);
  await player.nextFile();
  await restore(tracks);
  expect(localStorage.getItem(key)).toBe(stored);
  invoke.mockClear();
  return () => expect(localStorage.getItem(key)).toBe(stored);
}

const savedSpanish = { ...spanish, id: 3 };

it("toggling on after a carried Off brings back this file's saved track and keeps it stored", async () => {
  const unchanged = await carriedOff(savedSpanish, [english, savedSpanish]);
  await player.toggleSubtitles();
  expect(invoke).toHaveBeenCalledWith(...sid("3"));
  unchanged();
  // Brought back, it is a pick like any restored track.
  await nextWithSaved(null, [english, spanish]);
  expect(invoke).toHaveBeenCalledWith(...sid("1"));
});

it.each([
  ["the carried language before the saved track", savedSpanish, "2"],
  ["the saved one of two tracks in the carried language", { ...english, id: 4, title: "Forced" }, "4"],
])("toggling on after a carried Off picks %s", async (_name, saved, id) => {
  await carriedOff(saved, [japanese, english, saved], "eng");
  await player.toggleSubtitles();
  expect(invoke).toHaveBeenCalledWith(...sid(id));
});

const sidecarB = { ...english, id: 5, external: true, externalPath: "C:/B.srt" };
const subAdd = ["mpv_command", { name: "sub-add", args: ["C:/B.srt", "select"] }] as const;

/** The disk answers of B's saved sidecar, both for its check and its save. */
function sidecarDisk() {
  const disk = vi.spyOn(player as unknown as { diskOf(): Promise<string | null> }, "diskOf").mockResolvedValue("disk");
  return () => disk.mockRestore();
}

it.each([undefined, "eng", "fre"])("toggling on after a carried Off adds the saved sidecar and keeps it stored (carried language: %s)", async (lang) => {
  const restoreDisk = sidecarDisk();
  try {
    const unchanged = await carriedOff(sidecarB, [spanish, { ...english, title: "Signs" }].slice(0, lang ? 2 : 1), lang);
    engineTracks([spanish, { ...sidecarB, selected: true }]);
    await player.toggleSubtitles();
    expect(invoke).toHaveBeenCalledWith(...subAdd);
    expect(invoke).toHaveBeenCalledWith(...sid("5"));
    unchanged();
    // The language carried on is the one from before, if there was one.
    invoke.mockImplementation(async () => null);
    await nextWithSaved(null, [english, { ...spanish, id: 6, lang: "fre" }]);
    expect(invoke).toHaveBeenCalledWith(...sid(lang === "fre" ? "6" : "2"));
  } finally { restoreDisk(); }
});

/** mpv refuses to add a subtitle; everything else reads these tracks. */
function refuseSubAdd(tracks: (typeof track)[]) {
  engineTracks(tracks);
  const read = invoke.getMockImplementation()!;
  invoke.mockImplementation((async (command: string, args?: unknown) => {
    if (command === "mpv_command") throw new Error("gone");
    return read(command, args);
  }) as never);
}

it("toggling on still works when the saved sidecar is gone", async () => {
  const restoreDisk = sidecarDisk();
  try {
    await carriedOff(sidecarB, [spanish]);
    refuseSubAdd([spanish]);
    await player.toggleSubtitles();
    expect(invoke).toHaveBeenCalledWith(...sid("1"));
  } finally { restoreDisk(); }
});

it.each([false, true])("a saved sidecar in the carried language beats an embedded track (sidecar gone: %s)", async (gone) => {
  const restoreDisk = sidecarDisk();
  try {
    player.tracks = [english];
    await player.setSubtitleTrack(2);
    rememberSubtitle(subtitleKey(player.queue[1].path, null), sidecarB, "disk");
    await player.nextFile();
    const signs = { ...english, title: "Signs" };
    if (gone) refuseSubAdd([spanish, signs]);
    await restore([{ ...spanish, selected: true }, signs]);
    expect(invoke).toHaveBeenCalledWith(...subAdd);
    if (gone) expect(invoke).toHaveBeenCalledWith(...sid("2"));
    else expect(invoke).not.toHaveBeenCalledWith(...sid("2"));
  } finally { restoreDisk(); }
});

it("the old file's tracks are not listed for a file that is still loading", async () => {
  await player.playQueueIndex(1);
  expect(player.loading).toBe(true);
  engineTracks([{ ...english, selected: true }]); // mpv still has the old file
  await player.setSubtitleTrack("no");
  await player.setAudioTrack(1);
  expect(player.tracks).toEqual([]);
  await internal.onFileLoaded();
  expect(player.tracks).toHaveLength(1);
});

it.each(["ended", "started"])("a track read during which a load %s is not listed", async (load) => {
  await player.playQueueIndex(1);
  player.loading = load === "ended";
  engineTracks([{ ...english, selected: true }]);
  const read = invoke.getMockImplementation()!;
  let release!: () => void;
  invoke.mockImplementationOnce(async () => null); // the aid write
  invoke.mockImplementationOnce((async (command: string, args?: unknown) => {
    await new Promise<void>(done => { release = done; });
    return read(command, args);
  }) as never);
  const switching = player.setAudioTrack(1);
  await vi.waitFor(() => expect(release).toBeTypeOf("function"));
  player.loading = load === "started";
  player.tracks = [spanish];
  release();
  await switching;
  expect(player.tracks).toEqual([spanish]);
});

it("a subtitle added while the next file loads still counts as on", async () => {
  await player.setSubtitleTrack("no");
  await player.nextFile();
  engineTracks([{ ...sidecarB, selected: true }]);
  expect(await player.addSubtitle("C:/B.srt")).toBe(true);
  expect(player.tracks).toEqual([]);
  invoke.mockImplementation(async () => null);
  await restore([spanish, english]);
  expect(invoke).toHaveBeenCalledWith(...sid("2"));
});

it("a file that loads while a subtitle is added keeps its saved choice", async () => {
  const key = subtitleKey(player.queue[1].path, null);
  rememberSubtitle(key, spanish);
  const stored = localStorage.getItem(key);
  await player.nextFile();
  const adding = player.addSubtitle("C:/B.srt");
  engineTracks([spanish, { ...english, selected: true }]); // B's own tracks
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith(...subAdd));
  player.loading = false;
  internal.subtitleStorageKey = key;
  await adding;
  expect(localStorage.getItem(key)).toBe(stored);
});

it.each([[true, "2"], [false, "no"]] as const)("Next while toggling on adds the saved sidecar carries what came of it (added: %s)", async (added, id) => {
  const restoreDisk = sidecarDisk();
  try {
    await carriedOff(sidecarB, [spanish]);
    let finish!: () => void;
    invoke.mockImplementationOnce(() => new Promise<null>((done, fail) => {
      finish = () => added ? done(null) : fail(new Error("gone"));
    }));
    const toggling = player.toggleSubtitles();
    await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
    await player.nextFile();
    finish();
    await toggling;
    invoke.mockClear();
    await restore([{ ...english, selected: id === "no" }]);
    expect(invoke).toHaveBeenCalledWith(...sid(id));
  } finally { restoreDisk(); }
});
