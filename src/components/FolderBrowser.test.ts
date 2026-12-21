import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS } from "../lib/types";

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

import FolderBrowser from "./FolderBrowser.svelte";
import { player } from "../lib/player.svelte";
import { ui } from "../lib/state.svelte";

const GONE = "C:\\Videos\\Gone.mkv";
const GOOD = "C:\\Videos\\Good.mkv";
const PRIOR = "C:\\Videos\\Prior.mkv";
const SERVER_URL = "http://192.168.1.50:8200/server-film.mp4";

type Answers = Record<string, (args: { path?: string; url?: string }) => unknown>;
let answers: Answers;

const listing = {
  path: "C:\\Videos",
  parent: null,
  entries: [
    { name: "Gone.mkv", path: GONE, kind: "media", size: 10, modified: 0 },
    { name: "Good.mkv", path: GOOD, kind: "media", size: 10, modified: 0 },
  ],
  more: 0,
  drives: false,
  places: [{ kind: "server", label: "Living room server", path: "http://192.168.1.50:8200/description.xml" }],
};

const called = (command: string) => mocks.invoke.mock.calls.some((call) => call[0] === command);
const rowButton = (container: HTMLElement, text: string) =>
  [...container.querySelectorAll("button")].find((b) => b.textContent?.includes(text));

describe("FolderBrowser closing after an open", () => {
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
      browse_list: () => listing,
      browse_recent: () => [],
      plan_open: (args) =>
        args.path === GOOD
          ? { kind: "video", queue: [{ path: GOOD, name: "Good.mkv", duration: null }], index: 0, folder: "C:\\Videos" }
          : Promise.reject("That file is gone."),
      resolve_link: () => Promise.reject("The media server did not answer."),
      dlna_browse: () => ({
        rows: [
          { id: "1", title: "Server film", container: false, url: SERVER_URL, reason: "", size: 10, mime: "video/mp4" },
        ],
        total: 1,
        start: 0,
      }),
    };
    mocks.invoke.mockClear();
    mocks.invoke.mockImplementation(
      async (command: string, args?: unknown) =>
        (await answers[command]?.(args as { path?: string; url?: string })) ?? null,
    );
    // A file from earlier is loaded: `hasFile` alone must not close the browser.
    player.hasFile = true;
    player.path = PRIOR;
    player.queue = [{ path: PRIOR, name: "Prior.mkv", duration: null }];
    player.settings.openInNewWindow = false;
    ui.dialog = "folders";
    ui.toasts = [];
    ui.linkWork = [];
  });

  afterEach(cleanup);

  it("stays open when the stale local file cannot be opened, despite the prior file", async () => {
    const { container, findByText } = render(FolderBrowser);
    await findByText("Gone.mkv");
    expect(player.hasFile).toBe(true);

    await fireEvent.doubleClick(rowButton(container, "Gone.mkv")!);

    await vi.waitFor(() => expect(called("plan_open")).toBe(true));
    await vi.waitFor(() => expect(ui.toasts.some((toast) => toast.text.includes("gone"))).toBe(true));
    expect(ui.dialog).toBe("folders");
    expect(container.textContent).toContain("Gone.mkv");
  });

  it("stays open when the server link fails, despite the prior file", async () => {
    const { container, findByText } = render(FolderBrowser);
    await findByText("Living room server");
    await fireEvent.click(rowButton(container, "Living room server")!);
    await findByText("Server film");
    expect(player.hasFile).toBe(true);

    await fireEvent.doubleClick(rowButton(container, "Server film")!);

    await vi.waitFor(() => expect(called("resolve_link")).toBe(true));
    await vi.waitFor(() => expect(ui.toasts.some((toast) => toast.text.includes("did not answer"))).toBe(true));
    expect(ui.dialog).toBe("folders");
    expect(container.textContent).toContain("Server film");
  });

  it("closes after a local file opens successfully", async () => {
    const { container, findByText } = render(FolderBrowser);
    await findByText("Good.mkv");

    await fireEvent.doubleClick(rowButton(container, "Good.mkv")!);

    await vi.waitFor(() => expect(ui.dialog).toBeNull());
    expect(player.path).toBe(GOOD);
  });

  it("closes after a server file opens successfully", async () => {
    answers.resolve_link = () => ({ kind: "stream", url: SERVER_URL });
    const { container, findByText } = render(FolderBrowser);
    await findByText("Living room server");
    await fireEvent.click(rowButton(container, "Living room server")!);
    await findByText("Server film");

    await fireEvent.doubleClick(rowButton(container, "Server film")!);

    await vi.waitFor(() => expect(ui.dialog).toBeNull());
  });

  it("reports the outcome directly: failure is false even with a prior file loaded", async () => {
    expect(player.hasFile).toBe(true);
    await expect(player.openPaths([GONE])).resolves.toBe(false);
    await expect(player.openLink(SERVER_URL)).resolves.toBe(false);
    await expect(player.openPaths([GOOD])).resolves.toBe(true);
  });
});
