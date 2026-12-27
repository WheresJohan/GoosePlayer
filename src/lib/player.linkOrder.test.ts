import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({}) }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setTitle: async () => undefined }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));
import { queueStore } from "./queueStore";
import { ui } from "./state.svelte";
import { player } from "./player.svelte";

const first = "https://www.youtube.com/watch?v=aaaaaaaaaaa";
const second = "https://www.youtube.com/watch?v=bbbbbbbbbbb";
const local = "C:\\fixture.mkv";
const answer = (job: string) => ({
  kind: "video", video: { job, title: job, duration: 200, isLive: false, heights: [360], chapters: [], channel: "" },
});
const calls = (name: string) => mocks.invoke.mock.calls.filter(([cmd]) => cmd === name);
function defer() {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  return { wait, release };
}
let pending: ReturnType<typeof defer>;
let entered: ReturnType<typeof defer>;
let block: string;
let rejectClose = false;
const props: Record<string, unknown> = {};

beforeEach(async () => {
  rejectClose = false;
  block = "";
  pending = defer();
  entered = defer();
  mocks.invoke.mockImplementation(async (cmd, raw) => {
    const url = (raw as { url?: string })?.url;
    if (cmd === block && url !== second) {
      block = "";
      entered.release();
      await pending.wait;
    }
    if (cmd === "close_file" && rejectClose) throw new Error("fixture");
    if (cmd === "mpv_load" || cmd === "yt_play") {
      const entry = props["playlist/0/id"];
      return entry ? { token: 12, ...(raw as { session: number; attempt: number }), entry } : "unbound";
    }
    if (cmd === "playback_state") {
      const owner = (raw as { owner: { entry: number } }).owner;
      return owner.entry === props["playlist/0/id"] ? props["eof-reached"] : null;
    }
    if (cmd === "mpv_get_property") return props[(raw as { name: string }).name] ?? null;
    if (cmd === "playback_intent") return true;
    if (cmd === "source_lost") return false;
    if (cmd === "source_disks") return ["A"];
    if (cmd === "resolve_link") return { kind: "stream", url };
    if (cmd === "yt_tools_status") return { installed: true };
    if (cmd === "yt_resolve") return answer(url!);
    if (cmd === "plan_open") return { kind: "video", queue: [{ path: local, name: local }], index: 0 };
    return null;
  });
  Object.assign(player.settings, { openInNewWindow: false, resumeEnabled: false });
  await player.goHome();
  mocks.invoke.mockClear();
  block = "yt_resolve";
});

describe("link resolution ordering", () => {
  it.each(["Home", "local", "page"])("keeps %s when an older page resolves", async (next) => {
    const opening = player.openLink(first);
    await entered.wait;
    if (next === "Home") await player.goHome();
    if (next === "local") expect(await player.openPath(local)).toBe(true);
    if (next === "page") expect(await player.openLink(second)).toBe(true);
    pending.release();
    expect(await opening).toBe(false);
    expect(calls("yt_play")).toHaveLength(next === "page" ? 1 : 0);
    if (next === "Home") expect(player.hasFile).toBe(false);
    else expect(player.path).toBe(next === "local" ? local : second);
  });

  it("plays one unsuperseded page with one resolve", async () => {
    pending.release();
    expect(await player.openLink(first)).toBe(true);
    expect(calls("yt_resolve")).toHaveLength(1);
    expect(calls("yt_play")).toHaveLength(1);
  });

  it.each(["flush_resume", "close_file"])("preserves a newer start during %s", async (command) => {
    block = command;
    const home = player.goHome();
    await entered.wait;
    expect(await player.openPath(local)).toBe(true);
    pending.release();
    await home;
    expect(player.path).toBe(local);
    expect(calls("close_file")).toHaveLength(command === "flush_resume" ? 0 : 1);
  });
});

// Hold the close and the following open independently, without timers.
async function hold(command: string, run: () => Promise<unknown>) {
  block = command;
  entered = defer();
  pending = defer();
  const done = run();
  await entered.wait;
  return { done, release: pending.release };
}

describe("opens during Home", () => {
  const direct = "https://example.invalid/movie.mp4";
  beforeEach(async () => {
    expect(await player.openLink(second)).toBe(true);
    expect(player.queue.length).toBeGreaterThan(0);
    mocks.invoke.mockClear();
  });

  it.each([
    ["yt_resolve", first], ["resolve_link", direct], ["plan_open", local], ["source_disks", local],
  ])("keeps the newer open waiting at %s", async (phase, path) => {
    const home = await hold("close_file", () => player.goHome());
    const next = await hold(phase, () => path === local ? player.openAt(local, 60, "A") : player.openLink(path));
    home.release();
    await home.done;
    expect(calls("close_file")).toHaveLength(1);
    expect(player.hasFile).toBe(false);
    next.release();
    expect(await next.done).toBe(true);
    expect(player.path).toBe(path);
    expect(calls(path === first ? "yt_play" : "mpv_load")).toHaveLength(1);
  });

  it("lets a second Home cancel a page still resolving", async () => {
    const home = await hold("close_file", () => player.goHome());
    const next = await hold("yt_resolve", () => player.openLink(first));
    await player.goHome();
    home.release();
    await home.done;
    next.release();
    expect(await next.done).toBe(false);
    expect(calls("yt_play")).toHaveLength(0);
    expect(player.hasFile).toBe(false);
  });

  it("stops the previous file even if the next disk is missing", async () => {
    const home = await hold("flush_resume", () => player.goHome());
    expect(await player.openAt(local, 60, "absent")).toBe(false);
    home.release();
    await home.done;
    expect(calls("close_file")).toHaveLength(1);
    expect(player.hasFile).toBe(false);
  });

  it("preserves a queue edit and rejects the stale local plan", async () => {
    const home = await hold("close_file", () => player.goHome());
    const next = await hold("plan_open", () => player.openPath(local));
    queueStore.replaceFromPlayback([{ path: direct, name: "another", duration: null }], 0, false);
    home.release();
    await home.done;
    next.release();
    expect(await next.done).toBe(false);
    expect(queueStore.state.entries).toHaveLength(1);
    expect(calls("mpv_load")).toHaveLength(0);
  });

  it("keeps the newer link while closing YouTube over a page", async () => {
    player.youtubeOpen = true;
    const close = await hold("youtube_close", () => player.closeYoutube());
    const next = await hold("yt_resolve", () => player.openLink(first));
    close.release();
    await close.done;
    expect(calls("close_file")).toHaveLength(1);
    next.release();
    expect(await next.done).toBe(true);
    expect(player.path).toBe(first);
  });
});


describe("native events during Home", () => {
  const events = player as unknown as { onEnded(): Promise<void>; onFileLoaded(): Promise<void> };
  beforeEach(async () => {
    expect(await player.openPath(local)).toBe(true);
    player.position = 44;
    ui.toasts = [];
    mocks.invoke.mockClear();
  });

  it("flushes before closing even after the screen has cleared", async () => {
    const home = await hold("flush_resume", () => player.goHome());
    expect(player.path).toBe("");
    expect(calls("flush_resume")).toHaveLength(1);
    expect(calls("close_file")).toHaveLength(0);
    home.release();
    await home.done;
    expect(calls("close_file")).toHaveLength(1);
  });

  it("ignores a late file-loaded while Home closes", async () => {
    const home = await hold("close_file", () => player.goHome());
    await events.onFileLoaded();
    home.release();
    await home.done;
    expect(player.paused).toBe(true);
    expect(calls("mpv_get_property")).toHaveLength(0);
  });

  it("ignores late EOF even with an after-playback action", async () => {
    const home = await hold("close_file", () => player.goHome());
    const action = vi.spyOn(player, "runAfterPlayback").mockResolvedValue(undefined);
    player.settings.afterPlayback = "shutdown";
    try {
      await events.onEnded();
    } finally {
      player.settings.afterPlayback = "nothing";
      home.release();
      await home.done;
    }
    expect(action).not.toHaveBeenCalled();
    expect(player.ended).toBe(false);
  });

  it.each([true, false])("handles rejected close, replacement already started: %s", async (started) => {
    rejectClose = true;
    const home = await hold("close_file", () => player.goHome());
    if (started) expect(await player.openLink(second)).toBe(true);
    home.release();
    await home.done;
    const warnings = ui.toasts.length;
    if (!started) expect(await player.openLink(second)).toBe(true);
    expect(player.path).toBe(second);
    expect(calls("close_file")).toHaveLength(1);
    expect(warnings).toBe(started ? 0 : 1);
  });
});


describe("completion requires the current engine entry", () => {
  const send = (event: string, fields = {}) =>
    (player as unknown as { handleEvent(e: object): void }).handleEvent({ event, ...fields });
  const eof = () => send("property-change", { name: "eof-reached", data: true });
  const end = (id?: number) => send("end-file", { reason: "eof", playlist_entry_id: id });
  const start = (id: number) => send("start-file", { playlist_entry_id: id });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
  beforeEach(async () => {
    vi.spyOn(player, "runAfterPlayback").mockResolvedValue(undefined);
    Object.assign(player.settings, { afterPlayback: "shutdown", repeat: "off", autoplayNext: false, resumeEnabled: true });
    Object.assign(props, { "playlist/0/id": 76, "playlist-playing-pos": 0, "eof-reached": false });
    expect(await player.openPath(local)).toBe(true);
    mocks.invoke.mockClear();
  });

  it.each(["shutdown", "close", "autoplay"])("drops unseen old start and both EOF signals while reopening (%s)", async (mode) => {
    if (mode === "close") player.settings.afterPlayback = "close";
    const next = await hold("mpv_load", () => player.openPath(local));
    if (mode === "autoplay") {
      player.settings.autoplayNext = true;
      player.queue.push({ path: local, name: "next", duration: null });
    }
    props["eof-reached"] = true;
    start(76);
    send("file-loaded");
    end(76);
    eof();
    await settle();
    props["playlist/0/id"] = 3;
    props["eof-reached"] = false;
    next.release();
    await next.done;
    await settle();
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
    expect(calls("clear_resume")).toHaveLength(0);
    expect(calls("mpv_load")).toHaveLength(1);
    expect(player.ended).toBe(false);
  });

  it.each([3, 76])("handles reset or reused entry %s with delayed prior start", async (id) => {
    props["playlist/0/id"] = id;
    await player.openPath(local);
    start(id);
    start(76);
    end(76);
    end();
    eof();
    await settle();
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
    expect(calls("clear_resume")).toHaveLength(0);
    props["eof-reached"] = true;
    end(id);
    eof();
    await settle();
    send("file-loaded");
    await settle();
    eof();
    await settle();
    expect(player.runAfterPlayback).toHaveBeenCalledExactlyOnceWith("shutdown");
    expect(calls("clear_resume")).toHaveLength(1);
  });

  it("fails closed when the native entry is unavailable", async () => {
    props["playlist/0/id"] = null;
    await player.openPath(local);
    props["eof-reached"] = true;
    eof();
    await settle();
    expect(player.ended).toBe(false);
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
  });

  it("accepts confirmed keep-open EOF without start and respects repeat one", async () => {
    player.settings.repeat = "one";
    props["eof-reached"] = true;
    eof();
    await settle();
    expect(player.ended).toBe(true);
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
  });

  it("accepts a genuine playback error", async () => {
    send("end-file", { reason: "error", playlist_entry_id: 76 });
    await settle();
    expect(player.hasFile).toBe(false);
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
  });

  it("accepts genuine EOF during the IPC return after confirmation", async () => {
    const next = await hold("mpv_load", () => player.openPath(local));
    props["playlist/0/id"] = 4;
    props["eof-reached"] = true;
    eof();
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
    next.release();
    await next.done;
    await settle();
    expect(player.runAfterPlayback).toHaveBeenCalledExactlyOnceWith("shutdown");
  });

  it("handles a matching early error without running completion", async () => {
    const next = await hold("mpv_load", () => player.openPath(local));
    props["playlist/0/id"] = 4;
    send("end-file", { reason: "error", playlist_entry_id: 4 });
    next.release();
    await next.done;
    await settle();
    expect(player.hasFile).toBe(false);
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
  });

  it("does not rearm on stale false or file-loaded after completion", async () => {
    props["eof-reached"] = true;
    eof();
    await settle();
    send("property-change", { name: "eof-reached", data: false });
    send("file-loaded");
    await settle();
    eof();
    await settle();
    expect(calls("clear_resume")).toHaveLength(1);
  });

  it("rearms replay only on confirmed new playback", async () => {
    props["eof-reached"] = true;
    eof();
    await settle();
    await player.replay();
    eof();
    await settle();
    expect(player.runAfterPlayback).toHaveBeenCalledTimes(1);
    props["eof-reached"] = false;
    send("property-change", { name: "eof-reached", data: false });
    await settle();
    props["eof-reached"] = true;
    eof();
    await settle();
    expect(player.runAfterPlayback).toHaveBeenCalledTimes(2);
  });

  it.each(["skipped", "committed", "wrong attempt", "old skipped"])(
    "isolates delayed live audio during overlapping quality switches: %s", async (mode) => {
      expect(await player.openLink(second)).toBe(true);
      const audio = defer();
      const newer = defer();
      const original = mocks.invoke.getMockImplementation()!;
      type Request = { height: number; attempt: number; session: number };
      const requests: Request[] = [];
      mocks.invoke.mockImplementation(async (cmd, raw) => {
        if (cmd !== "yt_play") return original(cmd, raw);
        const request = raw as Request;
        requests.push(request);
        const old = request.height === 360;
        await (old ? audio : newer).wait;
        if (old ? mode === "old skipped" : mode === "skipped") return "skipped";
        const prior = old || mode === "wrong attempt";
        return { ...(prior ? requests[0] : request), token: prior ? 21 : 22, entry: prior ? 8 : 9 };
      });
      props["playlist/0/id"] = 8;
      const a = player.setYtHeight(360);
      const b = player.setYtHeight(720);
      const reverse = mode === "old skipped";
      if (reverse) {
        props["playlist/0/id"] = 9;
        newer.release();
        await b;
      }
      audio.release();
      await a;
      props["eof-reached"] = !reverse;
      end(8);
      eof();
      await settle();
      expect(player.runAfterPlayback).not.toHaveBeenCalled();
      if (!reverse) {
        newer.release();
        await b;
      }
      end(8);
      eof();
      await settle();
      expect(player.runAfterPlayback).not.toHaveBeenCalled();
      expect(calls("clear_resume")).toHaveLength(0);
      expect(requests[0].session).toBe(requests[1].session);
      expect(requests[0].attempt).not.toBe(requests[1].attempt);
      if (reverse || mode === "committed") {
        props["playlist/0/id"] = 9;
        props["eof-reached"] = true;
        eof();
        end(9);
        await settle();
        expect(player.runAfterPlayback).toHaveBeenCalledTimes(1);
      }
      expect(calls("shutdown_pc")).toHaveLength(0);
      expect(calls("quit_app")).toHaveLength(0);
    },
  );

  it("handles the current quality error even when an older error follows during audio setup", async () => {
    expect(await player.openLink(second)).toBe(true);
    const next = await hold("yt_play", () => player.setYtHeight(720));
    props["playlist/0/id"] = 9;
    send("end-file", { reason: "error", playlist_entry_id: 9 });
    send("end-file", { reason: "error", playlist_entry_id: 8 });
    next.release();
    await next.done;
    await settle();
    expect(player.hasFile).toBe(false);
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
  });

  it("checks live EOF again after the disk probe", async () => {
    props["eof-reached"] = true;
    const probe = await hold("source_lost", async () => eof());
    props["eof-reached"] = false;
    probe.release();
    await settle();
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
    expect(calls("clear_resume")).toHaveLength(0);
    props["eof-reached"] = true;
    eof();
    await settle();
    expect(player.runAfterPlayback).toHaveBeenCalledTimes(1);
  });

  it("ignores a delayed check after seek", async () => {
    props["eof-reached"] = true;
    const probe = await hold("playback_state", async () => eof());
    props["eof-reached"] = false;
    await player.seekTo(2);
    probe.release();
    await settle();
    expect(player.runAfterPlayback).not.toHaveBeenCalled();
    expect(calls("clear_resume")).toHaveLength(0);
  });
});

it.each(["close", "shutdown"] as const)("does not send a separate unguarded %s IPC", async (action) => {
  await player.runAfterPlayback(action);
  expect(calls("shutdown_pc")).toHaveLength(0);
  expect(calls("quit_app")).toHaveLength(0);
});


describe("guarded completion IPC", () => {
  const emit = (event: object) => (player as unknown as { handleEvent(e: object): void }).handleEvent(event);
  const drain = async () => { for (let i = 0; i < 100; i++) await Promise.resolve(); };
  const hint = (tagged: boolean, id: number) => emit(tagged
    ? { event: "end-file", reason: "eof", playlist_entry_id: id }
    : { event: "property-change", name: "eof-reached", data: true });
  beforeEach(() => {
    vi.restoreAllMocks();
    block = "";
    ui.toasts = [];
    localStorage.setItem("gooseplayer.ytHeight", "360");
    Object.assign(player.settings, { resumeEnabled: true, repeat: "off", autoplayNext: false, afterPlayback: "shutdown" });
    Object.assign(props, { "playlist/0/id": 10, "eof-reached": false });
  });

  it("discards initial ytPlay rejection after a newer quality has completed", async () => {
    const original = mocks.invoke.getMockImplementation()!;
    const firstStarted = defer(), fail = defer();
    mocks.invoke.mockImplementation(async (cmd, raw) => {
      if (cmd === "yt_play" && (raw as { height: number }).height === 360) {
        firstStarted.release();
        await fail.wait;
        throw Error("obsolete initial failure");
      }
      return original(cmd, raw);
    });
    const opening = player.openLink(second);
    await firstStarted.wait;
    props["playlist/0/id"] = 12;
    await player.setYtHeight(1080);
    props["eof-reached"] = true;
    hint(true, 12);
    await drain();
    fail.release();
    await opening;
    expect(player.path).toBe(second);
    expect(player.ended).toBe(true);
    expect(calls("completion_action")).toHaveLength(1);
    expect(ui.toasts.some(t => t.text.includes("obsolete initial failure"))).toBe(false);
  });

  it("bounds rearm reads and ignores overlapping progress while seeking", async () => {
    await player.openPath(local);
    await drain();
    mocks.invoke.mockClear();
    props["eof-reached"] = null;
    const probe = await hold("playback_state", () => player.seekTo(2));
    const progress = () => emit({ event: "property-change", name: "time-pos", data: 3 });
    for (let i = 0; i < 20; i++) progress();
    expect(calls("playback_state")).toHaveLength(1);
    probe.release();
    await probe.done;
    await drain();
    for (let i = 0; i < 20; i++) { progress(); await drain(); }
    expect(calls("playback_state")).toHaveLength(8);
    props["eof-reached"] = true;
    hint(false, 10);
    await drain();
    expect(calls("completion_action")).toHaveLength(0);
  });

  it("rearms after pause while the seek command is outstanding", async () => {
    await player.openPath(local);
    const seek = await hold("mpv_command", () => player.seekTo(3));
    await player.togglePause();
    seek.release();
    await seek.done;
    await drain();
    props["eof-reached"] = true;
    hint(true, 10);
    await drain();
    expect(calls("completion_action")).toHaveLength(1);
  });

  it.each(["close", "shutdown"] as const)("requires fresh playback after a failed replacement before %s", async action => {
    player.settings.afterPlayback = action;
    await player.openPath(local);
    const original = mocks.invoke.getMockImplementation()!;
    const wait = defer();
    mocks.invoke.mockImplementation(async (cmd, raw) => {
      if (cmd === "plan_open") { await wait.wait; throw Error("fixture"); }
      return original(cmd, raw);
    });
    const next = player.openPath("C:/other.mkv");
    await player.togglePause();
    props["eof-reached"] = true;
    hint(true, 10);
    await drain();
    expect.soft(calls("playback_intent").at(-1)?.[1]).toMatchObject({ attempt: 0 });
    expect.soft(calls("completion_action")).toHaveLength(0);
    wait.release();
    expect(await next).toBe(false);
    await drain();
    hint(true, 10);
    await drain();
    expect(calls("completion_action")).toHaveLength(0);
    expect(calls("clear_resume")).toHaveLength(0);

    props["eof-reached"] = false;
    emit({ event: "playback-restart" });
    await drain();
    props["eof-reached"] = true;
    hint(true, 10);
    await drain();
    expect(calls("completion_action")).toHaveLength(1);
    expect(calls("completion_action")[0][1]).toMatchObject({ action });
  });

  it("revokes a pending shutdown when settings change to nothing", async () => {
    await player.openPath(local);
    props["eof-reached"] = true;
    const action = await hold("completion_action", async () => hint(false, 10));
    const prior = calls("playback_intent").length;
    player.patchSettings({ afterPlayback: "nothing" });
    action.release();
    await drain();
    expect(calls("playback_intent").length).toBeGreaterThan(prior);
    expect(calls("shutdown_pc")).toHaveLength(0);
  });

  it.each(["reject", "stale"])("suppresses power when intent acknowledgement is %s", async mode => {
    const original = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd, raw) => {
      if (cmd === "playback_intent") {
        if (mode === "reject") throw Error("IPC");
        return false;
      }
      return original(cmd, raw);
    });
    await player.openPath(local);
    props["eof-reached"] = true;
    hint(false, 10);
    await drain();
    expect(calls("completion_action")).toHaveLength(0);
  });

  it.each([true, false])("ambiguous errors preserve the queue, bound=%s", async bound => {
    if (!bound) props["playlist/0/id"] = null;
    await player.openPath(local);
    player.queue = [...player.queue, { path: second, name: second, duration: null }];
    emit({ event: "end-file", reason: "error", playlist_entry_id: bound ? undefined : 72 });
    await drain();
    expect(player.path).toBe(local);
    expect(calls("yt_play")).toHaveLength(0);
    expect(calls("completion_action")).toHaveLength(0);
  });

  it("suppresses completion when source verification fails", async () => {
    await player.openPath(local);
    const original = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (cmd === "source_lost") throw Error("fixture");
      return original(cmd, args);
    });
    props["eof-reached"] = true;
    hint(false, 10);
    await drain();
    expect(calls("completion_action")).toHaveLength(0);
    expect(calls("clear_resume")).toHaveLength(0);
  });

  for (const mode of ["superseded", "success", "live", "early", "late"]) {
    for (const tagged of [true, false]) {
      it.each(["shutdown", "close", "autoplay"] as const)(`${mode}, tagged=${tagged}, %s`, async (action) => {
        const original = mocks.invoke.getMockImplementation()!;
        const audio = defer(), newest = defer();
        mocks.invoke.mockImplementation(async (cmd, raw) => {
          const request = raw as { height: number; attempt: number; session: number };
          if (cmd === "yt_play" && request.height === 720) {
            await audio.wait;
            if (mode === "late") throw Error("stale 720");
            if (mode === "superseded" || mode === "live") return "skipped";
            return { ...request, token: 11, entry: 11 };
          }
          if (cmd === "yt_play" && request.height === 1080) await newest.wait;
          if (cmd === "mpv_load") Object.assign(props, { "playlist/0/id": 13, "eof-reached": false });
          if (cmd === "completion_action") return true;
          return original(cmd, raw);
        });
        expect(await player.openLink(second)).toBe(true);
        await drain();
        player.position = 180;
        player.live = mode === "live";
        if (action === "autoplay") {
          player.queue = [...player.queue, { path: local, name: local, duration: null }];
          player.settings.autoplayNext = true;
          player.settings.afterPlayback = "nothing";
        } else player.settings.afterPlayback = action;
        mocks.invoke.mockClear();
        const old = player.setYtHeight(720);
        const id = mode === "success" || mode === "live" ? 11 : 10;
        props["playlist/0/id"] = id;
        const current = player.setYtHeight(1080);
        props["eof-reached"] = true;
        if (mode === "early") hint(tagged, id);
        if (mode !== "late") { audio.release(); await old; }
        if (mode !== "early") hint(tagged, id);
        await drain();
        for (const cmd of ["completion_action", "history_record", "clear_resume", "mpv_load"]) expect(calls(cmd)).toHaveLength(0);
        expect(ui.toasts.some(t => t.text.includes("720"))).toBe(false);
        Object.assign(props, { "playlist/0/id": 12, "eof-reached": false });
        newest.release();
        await current;
        await drain();
        props["eof-reached"] = true;
        hint(tagged, 12);
        await drain();
        if (mode === "late") { audio.release(); await old; }
        hint(!tagged, 12);
        await drain();
        expect(ui.toasts.some(t => t.text.includes("720"))).toBe(false);
        expect(calls("clear_resume")).toHaveLength(1);
        expect(calls("shutdown_pc")).toHaveLength(0);
        expect(calls("quit_app")).toHaveLength(0);
        if (action === "autoplay") {
          expect(player.path).toBe(local);
          expect(calls("mpv_load")).toHaveLength(1);
          props["eof-reached"] = true;
          hint(tagged, 13);
          await drain();
          expect(calls("clear_resume")).toHaveLength(2);
          expect(calls("completion_action")).toHaveLength(0);
        } else {
          expect(calls("completion_action")).toHaveLength(1);
          expect(calls("completion_action")[0][1]).toMatchObject({ action, owner: { entry: 12 } });
          if (action === "shutdown") {
            const toast = ui.toasts.find(t => t.text === "Shutting down in 30 seconds");
            toast?.action?.run();
            expect(calls("cancel_shutdown")).toHaveLength(1);
          }
        }
      });
    }
  }
});

describe("multi-file open ordering", () => {
  const firstPair = ["C:\\A.mkv", "C:\\B.mkv"];
  const secondPair = [local, "C:\\D.mkv"];

  beforeEach(() => {
    Object.assign(props, { "playlist/0/id": 20, "eof-reached": false });
    const original = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      const result = await original(cmd, args);
      if (cmd !== "plan_paths") return result;
      const { paths } = args as { paths: string[] };
      return { kind: "video", queue: paths.map(path => ({ path, name: path })), index: 0 };
    });
  });

  it.each(["Home", "single file", "another pair"])("keeps %s when the first plan arrives last", async next => {
    const old = await hold("plan_paths", () => player.openPaths(firstPair));
    if (next === "Home") await player.goHome();
    if (next === "single file") expect(await player.openPath(local)).toBe(true);
    if (next === "another pair") expect(await player.openPaths(secondPair)).toBe(true);
    const expected = next === "Home" ? [] : next === "single file" ? [local] : secondPair;
    const writes = calls("queue_set").length;
    old.release();
    expect(await old.done).toBe(false);
    expect(player.path).toBe(expected[0] ?? "");
    expect(player.queue.map(item => item.path)).toEqual(expected);
    expect(queueStore.state.entries.map(entry => entry.source)).toEqual(expected);
    expect(calls("queue_set")).toHaveLength(writes);
    expect(calls("mpv_load")).toHaveLength(expected.length ? 1 : 0);
  });

  it("loads the first file once and keeps the selected order without a newer request", async () => {
    expect(await player.openPaths(firstPair)).toBe(true);
    expect(player.path).toBe(firstPair[0]);
    expect(player.queue.map(item => item.path)).toEqual(firstPair);
    expect(queueStore.state.entries.map(entry => entry.source)).toEqual(firstPair);
    expect(calls("mpv_load")).toHaveLength(1);
  });
});

describe("delayed file selections", () => {
  const movie = "C:/old.mkv";
  const subtitle = "C:/old.srt";
  const playlist = "C:/list.m3u";
  beforeEach(() => {
    Object.assign(props, { "playlist/0/id": 22, "eof-reached": false });
    const original = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      const result = await original(cmd, args);
      if (cmd === "plan_open" && (args as {path:string}).path === playlist) return { kind: "playlist" };
      if (cmd === "resolve_link") return { kind: "stream", url: "https://example.invalid/stale.mp4" };
      if (cmd === "plan_paths") return { kind: "video", queue: [{ path: movie, name: movie }], index: 0 };
      return result;
    });
  });

  it("ignores a resolved playlist after Home", async () => {
    const old = await hold("resolve_link", () => player.openPath(playlist));
    await player.goHome();
    old.release();
    expect(await old.done).toBe(false);
    expect(player.hasFile).toBe(false);
    expect(calls("mpv_load")).toHaveLength(0);
  });

  it.each(["single", "pair", "unchanged", "stream"])("attaches subtitles only to the selected session (%s)", async mode => {
    const keep = mode === "unchanged" || mode === "stream";
    if (mode === "stream") {
      expect(await player.openPaths(["https://example.invalid/video.mp4", subtitle])).toBe(true);
    } else {
      const files = mode === "single" ? [movie, subtitle] : [movie, "C:/extra.mkv", subtitle];
      const old = await hold(mode === "single" ? "plan_open" : "plan_paths", () => player.openPaths(files));
      if (!keep) expect(await player.openPath(local)).toBe(true);
      old.release();
      expect(await old.done).toBe(keep);
    }
    const add = vi.spyOn(player, "addSubtitle").mockResolvedValue(true);
    try {
      await (player as unknown as { onFileLoaded(): Promise<void> }).onFileLoaded();
      expect(add.mock.calls).toEqual(keep ? [[subtitle]] : []);
    } finally {
      add.mockRestore();
    }
  });
});
