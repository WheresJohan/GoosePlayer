import { render } from "@testing-library/svelte";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS } from "./types";

type Handler = (event: { payload: unknown }) => void;
const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
  events: new Map<string, (event: { payload: unknown }) => void>(),
  engine: { handler: (_event: unknown) => undefined as void },
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    theme: async () => "dark",
    onThemeChanged: async () => () => undefined,
    onResized: async () => () => undefined,
    onMoved: async () => () => undefined,
    setTitle: async () => undefined,
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: Handler) => {
    mocks.events.set(name, handler);
    return () => undefined;
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async (handler: (event: unknown) => void) => {
    mocks.engine.handler = handler;
    return () => undefined;
  },
  observeProperties: async () => () => undefined,
}));

import Toasts from "../components/Toasts.svelte";
import { player } from "./player.svelte";
import { ui } from "./state.svelte";

const PAGE = "https://www.youtube.com/watch?v=aaaaaaaaaaa";
const FILE = "https://example.com/film.mp4";
const OPENING = "Opening the link…";
const video = { job: "job-1", title: "A video", channel: "", duration: 10, chapters: [], heights: [240], isLive: false };

/** What the window says about links, newest last. */
const shown = () => ui.linkWork.map((work) => work.text);
const called = (command: string) => mocks.invoke.mock.calls.some((call) => call[0] === command);

function deferred() {
  let resolve!: (value: unknown) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<unknown>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

let answers: Record<string, () => unknown>;

describe("a link on its way is shown in words", () => {
  beforeAll(async () => {
    mocks.invoke.mockImplementation(async (command) =>
      command === "bootstrap"
        ? { version: "1", settings: structuredClone(DEFAULT_SETTINGS), screenshotDir: "", args: [] }
        : null,
    );
    await player.boot();
    expect(ui.error).toBe("");
  });

  beforeEach(() => {
    answers = {
      yt_tools_status: () => ({ installed: true }),
      yt_resolve: () => ({ kind: "video", video }),
      resolve_link: () => ({ kind: "stream", url: FILE }),
    };
    mocks.invoke.mockClear();
    mocks.invoke.mockImplementation(async (command) => (await answers[command]?.()) ?? null);
    ui.linkWork = [];
    ui.toasts = [];
    player.queue = [];
  });

  it("names the download with its size, then the opening, until the film loads", async () => {
    const install = deferred();
    const resolve = deferred();
    answers.yt_tools_status = () => ({ installed: false });
    answers.yt_install = () => install.promise;
    answers.yt_resolve = () => resolve.promise;
    const { container } = render(Toasts);
    const open = player.openLink(PAGE);
    await vi.waitFor(() => expect(called("yt_install")).toBe(true));
    expect(shown()).toEqual([OPENING]);
    mocks.events.get("goose:link-helper-download")!({ payload: 66 });
    expect(shown()).toEqual(["Downloading the link helper, about 66 MB…"]);
    await vi.waitFor(() => expect(container.querySelector("[role=status]")?.textContent).toContain("about 66 MB"));
    install.resolve({ installed: true });
    await vi.waitFor(() => expect(called("yt_resolve")).toBe(true));
    expect(shown()).toEqual([OPENING]);
    resolve.resolve({ kind: "video", video });
    await open;
    expect(shown(), "the engine has not answered yet").toEqual([OPENING]);
    mocks.engine.handler({ event: "file-loaded" });
    expect(shown()).toEqual([]);
  });

  it("goes away after Cancel", async () => {
    answers.yt_tools_status = () => ({ installed: false });
    answers.yt_install = () => Promise.reject("The download was not started.");
    await player.openLink(PAGE);
    expect(shown()).toEqual([]);
    expect(ui.toasts.some((toast) => toast.text.includes("not started"))).toBe(true);
  });

  it("keeps the first link's download when a second link is refused", async () => {
    const install = deferred();
    answers.yt_tools_status = () => ({ installed: false });
    answers.yt_install = () => install.promise;
    const first = player.openLink(PAGE);
    await vi.waitFor(() => expect(called("yt_install")).toBe(true));
    answers.yt_install = () => Promise.reject("The link helper is not ready yet. Try again in a moment.");
    await player.openLink("https://www.youtube.com/watch?v=bbbbbbbbbbb");
    mocks.events.get("goose:link-helper-download")!({ payload: 66 });
    expect(shown()).toEqual(["Downloading the link helper, about 66 MB…"]);
    install.resolve({ installed: true });
    await first;
    mocks.engine.handler({ event: "file-loaded" });
    expect(shown()).toEqual([]);
  });

  it.each([
    ["the helper finds no video", PAGE, "yt_resolve"],
    ["the address cannot be read", FILE, "resolve_link"],
    ["the engine refuses the address", FILE, "mpv_load"],
    ["the engine refuses the video", PAGE, "yt_play"],
  ])("goes away when %s", async (_name, link, command) => {
    answers[command] = () => Promise.reject("no");
    await player.openLink(link);
    expect(shown()).toEqual([]);
  });

  it("goes away when the engine gives up on the address", async () => {
    await player.openLink(FILE);
    expect(shown()).toEqual([OPENING]);
    mocks.engine.handler({ event: "end-file", reason: "error" });
    expect(shown()).toEqual([]);
  });

  it("goes away on the way home", async () => {
    await player.openLink(FILE);
    await player.goHome();
    expect(shown()).toEqual([]);
  });

  it("goes away when the link is a list to choose from", async () => {
    answers.resolve_link = () => ({ kind: "playlist", entries: [{ name: "One", url: FILE }], skipped: 0 });
    await player.openLink("https://example.com/list.m3u");
    expect(shown()).toEqual([]);
    expect(ui.dialog).toBe("playlist");
  });

  it("shows for a list entry and a queue entry too, not for a local file", async () => {
    await player.playPlaylistEntry(0);
    expect(shown()).toEqual([OPENING]);
    mocks.engine.handler({ event: "file-loaded" });
    player.queue = [
      { path: FILE, name: "one", duration: null },
      { path: PAGE, name: "two", duration: null, kind: "yt" },
      { path: "C:\\film.mkv", name: "three", duration: null },
    ];
    player.queueIndex = 0;
    await player.nextFile();
    expect(shown()).toEqual([OPENING]);
    await player.nextFile();
    expect(shown(), "a local file replaced the link").toEqual([]);
  });

  it("does not end for the file before it", async () => {
    await player.openLink(FILE);
    const resolve = deferred();
    answers.yt_resolve = () => resolve.promise;
    const second = player.openLink(PAGE);
    await vi.waitFor(() => expect(called("yt_resolve")).toBe(true));
    mocks.engine.handler({ event: "file-loaded" });
    expect(shown()).toEqual([OPENING]);
    resolve.resolve({ kind: "video", video });
    await second;
    mocks.engine.handler({ event: "file-loaded" });
    expect(shown()).toEqual([]);
  });
});
