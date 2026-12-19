import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    theme: async () => "dark",
    onThemeChanged: async () => () => undefined,
    setTitle: async () => undefined,
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => undefined,
  observeProperties: async () => undefined,
}));

import { player } from "./player.svelte";

const video = {
  job: "job-1",
  title: "A video",
  channel: "A channel",
  duration: 10,
  chapters: [],
  heights: [240],
  isLive: false,
};

function resolveCount(): number {
  return mocks.invoke.mock.calls.filter((call) => call[0] === "yt_resolve").length;
}

describe("H7: one helper run per open", () => {
  beforeEach(() => {
    mocks.invoke.mockClear();
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "yt_tools_status") return { installed: true };
      if (command === "yt_resolve") return { kind: "video", video };
      return null;
    });
    player.queue = [];
    player.queueIndex = 0;
    player.settings.resumeEnabled = true;
  });

  it("resolves a page link exactly once through 'Open a link'", async () => {
    await player.openLink("https://www.youtube.com/watch?v=aaaaaaaaaaa");
    expect(resolveCount()).toBe(1);
    expect(player.path).toBe("https://www.youtube.com/watch?v=aaaaaaaaaaa");
  });

  it("resolves a resume exactly once", async () => {
    await player.openAt("https://www.youtube.com/watch?v=bbbbbbbbbbb", 12);
    expect(resolveCount()).toBe(1);
  });

  it("resolves a gooseplayer link (a first start's parsed address) exactly once", async () => {
    await player.openPath("https://www.youtube.com/watch?v=ccccccccccc");
    expect(resolveCount()).toBe(1);
  });

  it("resolves the next queue entry exactly once", async () => {
    player.queue = [
      { path: "https://www.youtube.com/watch?v=ddddddddddd", name: "one", duration: null, kind: "yt" },
      { path: "https://www.youtube.com/watch?v=eeeeeeeeeee", name: "two", duration: null, kind: "yt" },
    ];
    player.path = player.queue[0].path;
    player.hasFile = true;
    player.queueIndex = 0;
    await player.nextFile();
    expect(resolveCount()).toBe(1);
    expect(player.path).toBe("https://www.youtube.com/watch?v=eeeeeeeeeee");
  });
});
