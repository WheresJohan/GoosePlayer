import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({}) }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setTitle: async () => undefined }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import { player } from "./player.svelte";
import { ui, notify } from "./state.svelte";

const A = "C:\\Media\\A.mkv";
const B = "C:\\Media\\B.mkv";

let resumeMap: Record<string, number | null>;
let loadedPath = "";
let seeks: { path: string; seconds: number }[];
let clears: string[];
let seekGate: Promise<void> | null;
let lookupGates: Record<string, Promise<number | null> | undefined>;
let lookupCalled: string[];

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

beforeEach(() => {
  resumeMap = {};
  loadedPath = "";
  seeks = [];
  clears = [];
  seekGate = null;
  lookupGates = {};
  lookupCalled = [];
  ui.toasts = [];
  ui.countdown = null;
  player.settings = structuredClone(DEFAULT_SETTINGS);
  player.queue = [];
  player.queueIndex = -1;
  player.hasFile = false;
  player.path = "";
  player.name = "";
  player.title = "";
  player.position = 0;
  player.duration = 0;
  player.history = [];
  (player as unknown as { failedEntries: Set<string> }).failedEntries.clear();
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (command: string, args?: unknown) => {
    const payload = (args ?? {}) as Record<string, unknown>;
    if (command === "plan_open") {
      const path = String(payload.path);
      return {
        kind: "video",
        queue: [{ path, name: path.split("\\").pop(), duration: null }],
        index: 0,
        folder: null,
      };
    }
    if (command === "mpv_load") {
      loadedPath = String(payload.path);
      return null;
    }
    if (command === "mpv_command") {
      if (payload.name === "seek") {
        const seconds = Number((payload.args as unknown[])[0]);
        seeks.push({ path: loadedPath, seconds });
        if (seekGate) await seekGate;
      }
      return null;
    }
    if (command === "mpv_get_property") return null;
    if (command === "mpv_set_property") return null;
    if (command === "history_resume") {
      const source = String(payload.source);
      lookupCalled.push(source);
      if (lookupGates[source]) return await lookupGates[source];
      return resumeMap[source] ?? null;
    }
    if (command === "get_resume") return null;
    if (command === "history_clear_one") {
      clears.push(String(payload.source));
      return null;
    }
    if (command === "timing_reset") return { delay: 0, speed: 1 };
    if (command === "timing_restore") return { found: false };
    if (command === "close_file") return null;
    return null;
  });
});

afterEach(() => {
  ui.toasts = [];
});

function resumeAction(): (() => void) | undefined {
  const toast = ui.toasts.find((item) => item.text.startsWith("Resumed at "));
  return toast?.action?.run;
}

async function openAndLoad(path: string) {
  await player.openPath(path);
  await (player as unknown as { onFileLoaded(): Promise<void> }).onFileLoaded();
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("Start over is bound to its playback session", () => {
  it('review: invalidates before waiting for close on Home',async()=>{
    resumeMap[A]=45;
    await openAndLoad(A);
    const action=resumeAction()!;
    seeks=[];clears=[];
    const gate=deferred<void>();
    mocks.invoke.mockImplementationOnce(async cmd=>{if(cmd==='close_file')await gate.promise;});
    const home=player.goHome();
    action();await tick();gate.resolve();await home;
    console.log({seeks,clears});expect(clears).toEqual([]);expect(seeks).toEqual([]);
  });
  it('review: switching while the actual Start over seek is pending',async()=>{
    resumeMap[A]=45;await openAndLoad(A);const action=resumeAction()!;seeks=[];clears=[];
    const gate=deferred<void>();seekGate=gate.promise;action();await tick();
    expect(seeks).toEqual([{path:A,seconds:0}]);await openAndLoad(B);gate.resolve();await tick();expect(clears).toEqual([]);
  });
  it('review: failed deletion should not pretend the tile has gone',async()=>{
    resumeMap[A]=45;await openAndLoad(A);const action=resumeAction()!;seeks=[];clears=[];
    player.history=[{id:1,source:A,title:'A',kind:'file',position:45,duration:75,updated:1}];
    mocks.invoke.mockImplementation(async cmd=>{if(cmd==='history_clear_one')throw Error('DB unavailable');return null});
    action();await tick();expect(player.history).toHaveLength(1);
  });
  it("does nothing to B when A's saved resume action is triggered after switching", async () => {
    resumeMap[A] = 45;
    await openAndLoad(A);
    const action = resumeAction();
    expect(action).toBeTypeOf("function");
    expect(seeks).toEqual([{ path: A, seconds: 45 }]);
    notify("Saved something");

    await openAndLoad(B);
    expect(player.path).toBe(B);
    expect(resumeAction()).toBeUndefined();
    expect(ui.toasts.some((toast) => toast.text === "Saved something")).toBe(true);
    seeks = [];
    clears = [];

    action!();
    await tick();
    expect(seeks).toEqual([]);
    expect(clears).toEqual([]);
    expect(player.path).toBe(B);
  });

  it("keeps A -> B -> A sessions distinct even for the same path", async () => {
    resumeMap[A] = 45;
    await openAndLoad(A);
    const firstA = resumeAction()!;
    await openAndLoad(B);
    // Opening A again starts a new session with its own notice.
    await openAndLoad(A);
    expect(player.path).toBe(A);
    seeks = [];
    clears = [];
    firstA();
    await tick();
    expect(seeks, "the old A action does not seek the reopened A").toEqual([]);
    expect(clears, "the old A action does not delete the reopened A progress").toEqual([]);
  });

  it("drops a stale seek when switching while the resume seek is pending", async () => {
    resumeMap[A] = 45;
    await player.openPath(A);
    const gate = deferred<void>();
    seekGate = gate.promise;
    const loading = (player as unknown as { onFileLoaded(): Promise<void> }).onFileLoaded();
    await vi.waitFor(() => expect(seeks).toEqual([{ path: A, seconds: 45 }]));

    await player.openPath(B);
    expect(player.path).toBe(B);
    const before = seeks.length;
    clears = [];
    gate.resolve();
    await loading;
    expect(resumeAction(), "the stale load announces no resume action").toBeUndefined();
    expect(seeks.length).toBe(before);
    expect(clears).toEqual([]);
  });

  it("drops the old playback selection if another file is chosen while resuming", async () => {
    const lookupA = deferred<number | null>();
    lookupGates[A] = lookupA.promise;
    resumeMap[B] = null;
    const openA = player.openPath(A);
    await vi.waitFor(() => expect(lookupCalled).toContain(A));
    await openAndLoad(B);
    lookupA.resolve(45);
    await openA;
    expect(player.path).toBe(B);
    expect(resumeAction()).toBeUndefined();
  });

  it("a valid Start over starts the intended file at zero and clears its progress through fix 7", async () => {
    resumeMap[A] = 45;
    player.history = [
      { id: 1, source: A, title: "A", kind: "file", position: 45, duration: 100, updated: 1 },
    ];
    await openAndLoad(A);
    const action = resumeAction()!;
    seeks = [];
    clears = [];
    action();
    await vi.waitFor(() => expect(clears).toEqual([A]));
    expect(seeks).toContainEqual({ path: A, seconds: 0 });
    expect(player.history.some((entry) => entry.source === A)).toBe(false);
    expect(clears.every((source) => source === A)).toBe(true);
  });

  it("binds explicit history seeks to their source too", async () => {
    await openAndLoad(A);
    // clear notice from first load if any; use openAt for an explicit seek.
    ui.toasts = [];
    await player.openAt(A, 50);
    await (player as unknown as { onFileLoaded(): Promise<void> }).onFileLoaded();
    const action = resumeAction();
    expect(action).toBeTypeOf("function");
    expect(seeks).toContainEqual({ path: A, seconds: 50 });
    await openAndLoad(B);
    seeks = [];
    clears = [];
    action!();
    await tick();
    expect(seeks).toEqual([]);
    expect(clears).toEqual([]);
  });

  it("binds Start over's session release to its playback session", async () => {
    resumeMap[A] = 45;
    await openAndLoad(A);
    const action = resumeAction()!;
    action();
    await vi.waitFor(() =>
      expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(true),
    );
    const call = mocks.invoke.mock.calls.find(([cmd]) => cmd === "save_resume")!;
    expect(typeof (call[1] as { session?: unknown }).session).toBe("number");
  });

  it("binds completion cleanup and history callbacks to the playback session", async () => {
    await openAndLoad(A);
    await (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await vi.waitFor(() =>
      expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "clear_resume")).toBe(true),
    );
    const clear = mocks.invoke.mock.calls.find(([cmd]) => cmd === "clear_resume")!;
    expect(typeof (clear[1] as { session?: unknown }).session).toBe("number");
    const history = mocks.invoke.mock.calls.find(([cmd]) => cmd === "history_record")!;
    expect(typeof (history[1] as { session?: unknown }).session).toBe("number");
  });

  it("independent: old completion awaiting the crop filter cannot mark the new file finished", async () => {
    player.settings.autoplayNext = false;
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    player.paused = false;
    await player.startAutoCrop();
    expect(player.picture.autoCrop).toBe(true);
    const gate = deferred<void>();
    const original = mocks.invoke.getMockImplementation()!;
    let held = false;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (!held && cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf") {
        held = true;
        await gate.promise;
      }
      return original(cmd, args);
    });
    const old = (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await vi.waitFor(() => expect(held).toBe(true));
    await openAndLoad(B);
    player.duration = 120;
    player.position = 22;
    expect(player.ended).toBe(false);
    expect(player.path).toBe(B);
    mocks.invoke.mockClear();
    gate.resolve();
    await old;
    await tick();
    expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "clear_resume" || cmd === "history_record")).toEqual([]);
    expect(player.ended).toBe(false);
    expect(player.path).toBe(B);
  });

  it("independent: old A completion cannot mark reopened A finished", async () => {
    player.settings.autoplayNext = false;
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    player.paused = false;
    await player.startAutoCrop();
    const gate = deferred<void>();
    const original = mocks.invoke.getMockImplementation()!;
    let held = false;
    mocks.invoke.mockImplementation(async (cmd, args) => {
      if (!held && cmd === "mpv_set_property" && (args as { name?: string })?.name === "vf") {
        held = true;
        await gate.promise;
      }
      return original(cmd, args);
    });
    const old = (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await vi.waitFor(() => expect(held).toBe(true));
    await openAndLoad(B);
    await openAndLoad(A);
    player.duration = 75;
    player.position = 22;
    mocks.invoke.mockClear();
    gate.resolve();
    await old;
    await tick();
    expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd === "clear_resume" || cmd === "history_record")).toEqual([]);
    expect(player.ended).toBe(false);
    expect(player.path).toBe(A);
  });

  it("independent: replay after completion establishes fresh ownership before playback", async () => {
    player.settings.autoplayNext = false;
    await openAndLoad(A);
    player.hasFile = true;
    player.ended = true;
    (player as unknown as { endedHandled: boolean }).endedHandled = true;
    player.duration = 75;
    player.position = 75;
    player.paused = true;
    mocks.invoke.mockClear();
    await player.replay();
    await vi.waitFor(() =>
      expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(true),
    );
    const call = mocks.invoke.mock.calls.find(([cmd]) => cmd === "save_resume")!;
    const payload = call[1] as { path?: string; position?: number; session?: unknown };
    expect(payload.path).toBe(A);
    expect(payload.position).toBe(0);
    expect(typeof payload.session).toBe("number");
  });

  it("independent: Space replay after completion establishes fresh ownership before seeking", async () => {
    player.settings.autoplayNext = false;
    await openAndLoad(A);
    player.hasFile = true;
    player.ended = true;
    player.duration = 75;
    player.position = 75;
    player.paused = true;
    mocks.invoke.mockClear();
    await player.togglePlay();
    const saveIndex = mocks.invoke.mock.calls.findIndex(([cmd]) => cmd === "save_resume");
    expect(saveIndex).toBeGreaterThanOrEqual(0);
    const payload = mocks.invoke.mock.calls[saveIndex]![1] as {
      path?: string;
      position?: number;
      session?: unknown;
    };
    expect(payload.path).toBe(A);
    expect(payload.position).toBe(0);
    expect(typeof payload.session).toBe("number");
    const seekIndex = mocks.invoke.mock.calls.findIndex(
      ([cmd, args]) =>
        cmd === "mpv_command" && (args as { name?: string } | undefined)?.name === "seek",
    );
    expect(seekIndex).toBeGreaterThan(saveIndex);
  });

  it("independent: seek away from completion then Space releases ownership without forcing zero", async () => {
    player.settings.autoplayNext = false;
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    player.paused = false;
    await (player as unknown as { onEnded(): Promise<void> }).onEnded();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(false);
    mocks.invoke.mockClear();
    await player.seekTo(30);
    await tick();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(false);
    mocks.invoke.mockClear();
    await player.togglePlay();
    const save = mocks.invoke.mock.calls.find(([cmd]) => cmd === "save_resume");
    expect(save, "Space after seeking away restarts progress ownership").toBeDefined();
    const payload = save![1] as { path?: string; position?: number; session?: unknown };
    expect(payload.path).toBe(A);
    expect(payload.position).toBe(0);
    expect(typeof payload.session).toBe("number");
    const absoluteSeeks = mocks.invoke.mock.calls.filter(
      ([cmd, args]) =>
        cmd === "mpv_command" &&
        (args as { name?: string; args?: unknown[] } | undefined)?.name === "seek" &&
        (args as { args?: unknown[] }).args?.[1] === "absolute+exact",
    );
    expect(absoluteSeeks).toEqual([]);
  });

  it("independent: relative, percentage and Previous seeks away from completion keep their target", async () => {
    const finish = async () => {
      player.settings.autoplayNext = false;
      await openAndLoad(A);
      player.duration = 75;
      player.position = 75;
      player.paused = false;
      await (player as unknown as { onEnded(): Promise<void> }).onEnded();
      mocks.invoke.mockClear();
    };
    await finish();
    await player.seekBy(-10);
    await tick();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(false);
    mocks.invoke.mockClear();
    await player.togglePlay();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(true);
    expect(
      mocks.invoke.mock.calls.some(
        ([cmd, args]) =>
          cmd === "mpv_command" &&
          (args as { name?: string } | undefined)?.name === "seek",
      ),
      "relative seek target is not replaced by a zero seek",
    ).toBe(false);

    await finish();
    await player.seekPercent(40);
    await tick();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(false);
    mocks.invoke.mockClear();
    await player.togglePlay();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(true);
    expect(
      mocks.invoke.mock.calls.some(
        ([cmd, args]) =>
          cmd === "mpv_command" &&
          (args as { name?: string } | undefined)?.name === "seek",
      ),
    ).toBe(false);

    await finish();
    await player.prevFile();
    await tick();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(false);
    mocks.invoke.mockClear();
    await player.togglePlay();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(true);
    expect(
      mocks.invoke.mock.calls.some(
        ([cmd, args]) =>
          cmd === "mpv_command" &&
          (args as { name?: string } | undefined)?.name === "seek",
      ),
    ).toBe(false);
  });

  it("independent: completion ownership is bound to the originating session and source", async () => {
    player.settings.autoplayNext = false;
    await openAndLoad(A);
    player.duration = 75;
    player.position = 75;
    await (player as unknown as { onEnded(): Promise<void> }).onEnded();
    await openAndLoad(B);
    mocks.invoke.mockClear();
    await player.togglePlay();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(false);
    await openAndLoad(A);
    mocks.invoke.mockClear();
    await player.togglePlay();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "save_resume")).toBe(false);
  });

  it("leaves no active resume action after Home and after a playback error", async () => {
    resumeMap[A] = 45;
    await openAndLoad(A);
    const homeAction = resumeAction()!;
    await player.goHome();
    expect(resumeAction()).toBeUndefined();
    seeks = [];
    clears = [];
    homeAction();
    await tick();
    expect(seeks).toEqual([]);
    expect(clears).toEqual([]);

    await openAndLoad(A);
    const errorAction = resumeAction()!;
    (player as unknown as { onPlaybackError(): void }).onPlaybackError();
    expect(resumeAction()).toBeUndefined();
    seeks = [];
    clears = [];
    errorAction();
    await tick();
    expect(seeks).toEqual([]);
    expect(clears).toEqual([]);
  });
});
