import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({}) }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({}) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-mpv-api", () => ({}));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import { player } from "./player.svelte";
import { ui } from "./state.svelte";
import { DEFAULT_SETTINGS, type Settings } from "./types";

let server: Settings;

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

function installBackend(handleSave?: (page: Settings) => Promise<Settings>) {
  mocks.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "save_settings") {
      const page = (args as { settings: Settings }).settings;
      if (handleSave) return await handleSave(page);
      const merged: Settings = {
        ...structuredClone(page),
        linkTypeEnabled: server.linkTypeEnabled,
        shares: structuredClone(server.shares),
        mediaServers: structuredClone(server.mediaServers),
        librarySources: [...server.librarySources],
        libraryScanStamps: [...server.libraryScanStamps],
        lastUpdateCheck: server.lastUpdateCheck,
        keymap: structuredClone(server.keymap),
      };
      server = structuredClone(merged);
      return structuredClone(merged);
    }
    return null;
  });
}

function pageSnapshot(overrides: Partial<Settings> = {}): Settings {
  return { ...structuredClone(DEFAULT_SETTINGS), ...structuredClone(overrides) };
}

beforeEach(() => {
  vi.useFakeTimers();
  mocks.invoke.mockReset();
  ui.toasts = [];
  server = pageSnapshot({
    theme: "dark",
    volume: 80,
    linkTypeEnabled: true,
    shares: [{ name: "new", path: "\\\\NEW\\Share" }],
    mediaServers: [{ name: "new", description: "http://new.invalid/one.xml" }],
    librarySources: ["C:\\New"],
    libraryScanStamps: ["123|C:\\New"],
    lastUpdateCheck: 222,
    keymap: [{ action: "play-pause", label: "Play", group: "Playback", chords: ["Ctrl+Alt+F12"], editable: true }],
  });
  player.settings = pageSnapshot({
    theme: "dark",
    volume: 80,
    linkTypeEnabled: false,
    shares: [{ name: "gone", path: "\\\\GONE\\Share" }],
    mediaServers: [{ name: "gone", description: "http://gone.invalid/two.xml" }],
    librarySources: ["C:\\Gone"],
    libraryScanStamps: ["old stamp"],
    lastUpdateCheck: 111,
    keymap: [],
  });
  installBackend();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("settings persist merges with Rust-owned fields", () => {
  it("keeps native folders, shares, servers, stamps, update time and shortcuts after the debounce", async () => {
    player.patchSettings({ volume: 55 });
    await player.setTheme("light");
    await vi.advanceTimersByTimeAsync(300);

    expect(mocks.invoke).toHaveBeenCalledWith(
      "save_settings",
      expect.objectContaining({
        settings: expect.objectContaining({ volume: 55, theme: "light", librarySources: ["C:\\Gone"] }),
      }),
    );
    expect(player.settings.volume).toBe(55);
    expect(player.settings.theme).toBe("light");
    expect(player.settings.linkTypeEnabled).toBe(true);
    expect(player.settings.shares).toEqual([{ name: "new", path: "\\\\NEW\\Share" }]);
    expect(player.settings.mediaServers).toEqual([{ name: "new", description: "http://new.invalid/one.xml" }]);
    expect(player.settings.librarySources).toEqual(["C:\\New"]);
    expect(player.settings.libraryScanStamps).toEqual(["123|C:\\New"]);
    expect(player.settings.lastUpdateCheck).toBe(222);
    expect(player.settings.keymap[0].chords).toEqual(["Ctrl+Alt+F12"]);
    // A fresh settings-file reload sees the same merged state.
    const reloaded = JSON.parse(JSON.stringify(server)) as Settings;
    expect(reloaded.theme).toBe("light");
    expect(reloaded.volume).toBe(55);
    expect(reloaded.shares.map((share) => share.name)).toEqual(["new"]);
    expect(reloaded.mediaServers.map((item) => item.name)).toEqual(["new"]);
    expect(reloaded.librarySources).toEqual(["C:\\New"]);
    expect(reloaded.keymap[0].chords).toEqual(["Ctrl+Alt+F12"]);
  });

  it("does not roll back newer pending UI edits when an older save answers", async () => {
    const first = deferred<Settings>();
    let calls = 0;
    installBackend(async (page) => {
      if (calls++ === 0) return await first.promise;
      return { ...structuredClone(page), lastUpdateCheck: 333 };
    });

    player.setTheme("light");
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
    const sent = (mocks.invoke.mock.calls[0][1] as { settings: Settings }).settings;
    expect(sent.theme).toBe("light");

    // A newer UI change happens while the first save is still in flight.
    player.patchSettings({ volume: 33 });
    const staleAnswer: Settings = {
      ...structuredClone(sent),
      linkTypeEnabled: true,
      librarySources: ["C:\\New"],
      libraryScanStamps: ["123|C:\\New"],
      lastUpdateCheck: 222,
    };
    first.resolve(staleAnswer);
    await vi.advanceTimersByTimeAsync(0);
    expect(player.settings.theme).toBe("light");
    // The newer volume change stays; authoritative fields still arrive.
    expect(player.settings.volume).toBe(33);
    expect(player.settings.librarySources).toEqual(["C:\\New"]);
    expect(player.settings.lastUpdateCheck).toBe(222);

    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
    expect(player.settings.volume).toBe(33);
    expect(player.settings.lastUpdateCheck).toBe(333);
  });

  it("keeps new scan stamps and update timestamps from a pending save and shortcut rebind", async () => {
    const first = deferred<Settings>();
    let calls = 0;
    installBackend(async (page) => {
      if (calls++ === 0) return await first.promise;
      const merged: Settings = {
        ...structuredClone(page),
        keymap: structuredClone(server.keymap),
        shares: structuredClone(server.shares),
        mediaServers: structuredClone(server.mediaServers),
        librarySources: [...server.librarySources],
        libraryScanStamps: [...server.libraryScanStamps],
        lastUpdateCheck: server.lastUpdateCheck,
        linkTypeEnabled: server.linkTypeEnabled,
      };
      server = structuredClone(merged);
      return structuredClone(merged);
    });

    player.patchSettings({ volume: 44 });
    await vi.advanceTimersByTimeAsync(300);
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
    const sent = (mocks.invoke.mock.calls[0][1] as { settings: Settings }).settings;

    // While the page save is pending, native writers record a new scan and update stamp.
    server.libraryScanStamps = ["999|C:\\New"];
    server.lastUpdateCheck = 999;

    // A shortcut rebind arrives and only updates the keymap locally.
    mocks.invoke.mockImplementationOnce(async (command: string) => {
      if (command === "rebind_shortcut") {
        server.keymap = [{ action: "play-pause", label: "Play", group: "Playback", chords: ["Ctrl+Alt+F10"], editable: true }];
        return structuredClone(server);
      }
      return null;
    });
    const rebindPromise = player.rebind("play-pause", "Ctrl+Alt+F10");
    // A newer UI edit is also pending.
    player.patchSettings({ volume: 66, theme: "light" });
    await rebindPromise;
    // A rebind does not roll back pending UI edits.
    expect(player.settings.volume).toBe(66);
    expect(player.settings.keymap[0].chords).toEqual(["Ctrl+Alt+F10"]);

    first.resolve({
      ...structuredClone(sent),
      shares: server.shares,
      mediaServers: server.mediaServers,
      librarySources: server.librarySources,
      libraryScanStamps: ["999|C:\\New"],
      lastUpdateCheck: 999,
      linkTypeEnabled: server.linkTypeEnabled,
      keymap: server.keymap,
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(player.settings.volume).toBe(66);
    expect(player.settings.theme).toBe("light");
    expect(player.settings.libraryScanStamps).toEqual(["999|C:\\New"]);
    expect(player.settings.lastUpdateCheck).toBe(999);
    expect(player.settings.keymap[0].chords).toEqual(["Ctrl+Alt+F10"]);

    await vi.advanceTimersByTimeAsync(300);
    expect(server.libraryScanStamps).toEqual(["999|C:\\New"]);
    expect(server.lastUpdateCheck).toBe(999);
    expect(server.keymap[0].chords).toEqual(["Ctrl+Alt+F10"]);
    expect(server.volume).toBe(66);
  });
});
