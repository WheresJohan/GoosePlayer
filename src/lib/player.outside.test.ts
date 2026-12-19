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
import { ui } from "./state.svelte";

const shown = { host: "example.invalid", url: "https://example.invalid/page" };

function waitingCalls(): unknown[][] {
  return mocks.invoke.mock.calls.filter((call) => call[0] === "youtube_open_waiting");
}

describe("H2: the outside-link button sends the address the message shows", () => {
  beforeEach(() => {
    mocks.invoke.mockClear();
    ui.outside = null;
    ui.toasts = [];
  });

  it("passes the shown request's address to the command and clears the bar", async () => {
    mocks.invoke.mockImplementation(async (command: string) =>
      command === "youtube_open_waiting" ? "https://example.invalid/page" : null,
    );
    ui.outside = shown;
    await player.openWaitingOutside();
    expect(waitingCalls()).toEqual([
      ["youtube_open_waiting", { address: "https://example.invalid/page" }],
    ]);
    expect(ui.outside).toBeNull();
    expect(ui.toasts.map((toast) => toast.text)).toEqual([]);
  });

  it("warns instead of staying silent when the request is gone", async () => {
    mocks.invoke.mockImplementation(async (command: string) =>
      command === "youtube_open_waiting" ? null : null,
    );
    ui.outside = shown;
    await player.openWaitingOutside();
    expect(ui.outside).toBeNull();
    expect(ui.toasts).toHaveLength(1);
    expect(ui.toasts[0].text).toBe("That request is gone.");
    expect(ui.toasts[0].tone).toBe("warn");
  });

  it("does nothing and sends nothing when no message is shown", async () => {
    await player.openWaitingOutside();
    expect(waitingCalls()).toEqual([]);
    expect(ui.toasts).toEqual([]);
  });

  it("reports a refused open as a warning and still clears the bar", async () => {
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "youtube_open_waiting") throw "That address could not be opened in the browser.";
      return null;
    });
    ui.outside = shown;
    await player.openWaitingOutside();
    expect(ui.outside).toBeNull();
    expect(ui.toasts.map((toast) => toast.tone)).toEqual(["warn"]);
    expect(ui.toasts[0].text).toContain("could not be opened");
  });

  it("keeps a newer request that replaced the message while the click was answered", async () => {
    const newer = { host: "newer.invalid", url: "https://newer.invalid/two" };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command !== "youtube_open_waiting") return null;
      // The view asked for a newer page before Rust answered the old message's click.
      ui.outside = newer;
      return null;
    });
    ui.outside = shown;
    await player.openWaitingOutside();
    expect(ui.outside).toEqual(newer);
    expect(ui.toasts.map((toast) => toast.text)).toEqual(["That request is gone."]);
  });
});
