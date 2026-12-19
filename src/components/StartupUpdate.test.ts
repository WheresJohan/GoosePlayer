import { within, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS } from "../lib/types";

const { invoke } = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    theme: async () => "dark",
    onThemeChanged: async () => () => undefined,
    onResized: async () => () => undefined,
    onMoved: async () => () => undefined,
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("tauri-plugin-libmpv-api", () => ({ listenEvents: async () => () => undefined }));

const release = { version: "9.0.0", date: "", notes: "", size: 0 };

function mockStartup(enabled: boolean, check = vi.fn(() => Promise.resolve<unknown>(release))) {
  const download = vi.fn(() => Promise.resolve("update.exe"));
  const confirm = vi.fn(() => Promise.resolve("Install update"));
  const install = vi.fn(() => Promise.resolve());
  invoke.mockImplementation(async (command) => {
    switch (command) {
      case "bootstrap":
        return { settings: { ...DEFAULT_SETTINGS, checkUpdatesAtStart: enabled, keymap: [
          { action: "play-pause", label: "Play or pause", group: "Playback", chords: ["Space", "Enter"] },
        ] }, version: "1.0.0", screenshotDir: "", args: [] };
      case "update_check": return check();
      case "update_download": return download();
      case "plugin:dialog|message": return confirm();
      case "update_install": return install();
      case "history_in_progress": return [];
      default: return null;
    }
  });
  return { download, confirm, install };
}

async function renderApp() {
  const { default: App } = await import("../App.svelte");
  // Keep the test renderer on the same Svelte runtime as App after resetModules.
  const { render, fireEvent } = await import("@testing-library/svelte/pure");
  const { ui } = await import("../lib/state.svelte");
  const view = render(App);
  await waitFor(() => expect(ui.ready).toBe(true));
  expect(ui.error).toBe("");
  return { ...view, fireEvent, ui };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

describe("Startup updates", () => {
  beforeEach(() => {
    vi.resetModules();
    invoke.mockReset();
    vi.stubGlobal("__TAURI_INTERNALS__", { invoke });
  });

  afterEach(async () => {
    const { cleanup } = await import("@testing-library/svelte/pure");
    cleanup();
    const { ui, dismissToast } = await import("../lib/state.svelte");
    for (const toast of ui.toasts) dismissToast(toast.id);
    vi.unstubAllGlobals();
  });

  it.each([false, true])("shows no offer with startup enabled=%s and no update", async (enabled) => {
    mockStartup(enabled, vi.fn(async () => null));
    const view = await renderApp();
    expect(invoke.mock.calls.filter(([name]) => name === "update_check"))
      .toEqual(enabled ? [["update_check", { automatic: true }]] : []);
    expect(view.queryByRole("button", { name: "Update" })).toBeNull();
  });

  it("downloads once from the keyboard-accessible toast and waits for explicit confirmation", async () => {
    const { download, confirm } = mockStartup(true);
    const packageFile = deferred<string>();
    const answer = deferred<string>();
    download.mockReturnValueOnce(packageFile.promise);
    confirm.mockReturnValueOnce(answer.promise);
    const view = await renderApp();
    const { fireEvent } = view;
    const button = await view.findByRole("button", { name: "Update" });
    const action = view.ui.toasts[0].action!;
    const lastStartButton = view.getByRole("button", { name: "Open a link" });
    lastStartButton.focus();
    expect(await fireEvent.keyDown(lastStartButton, { key: "Tab" })).toBe(true);
    button.focus();
    expect(document.activeElement).toBe(button);
    expect(await fireEvent.keyDown(button, { key: " ", code: "Space" })).toBe(true);
    expect(await fireEvent.keyDown(button, { key: "Enter", code: "Enter" })).toBe(true);
    await fireEvent.click(button);
    action.run();
    expect(download).toHaveBeenCalledTimes(1);
    expect(confirm).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith("update_install");
    packageFile.resolve("update.exe");
    await waitFor(() => expect(confirm).toHaveBeenCalledTimes(1));
    const [, dialogOptions] = invoke.mock.calls.find(([name]) => name === "plugin:dialog|message")!;
    expect(dialogOptions).toMatchObject({
      message: expect.stringContaining("9.0.0"),
      buttons: { OkCancelCustom: ["Install update", "Cancel"] },
    });
    action.run();
    expect(download).toHaveBeenCalledTimes(1);
    expect(invoke).not.toHaveBeenCalledWith("update_install");
    answer.resolve("Install update");
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("update_install"));
    expect(view.ui.popover).toBeNull();
  });

  it("reports failed verification, retries the download, and reuses verified bytes after cancellation", async () => {
    const { download, confirm } = mockStartup(true);
    download.mockRejectedValueOnce("The update could not be verified.");
    confirm.mockResolvedValueOnce("Cancel");
    const view = await renderApp();
    const { fireEvent } = view;
    await fireEvent.click(await view.findByRole("button", { name: "Update" }));
    await view.findByText("The update could not be verified.");
    expect(confirm).not.toHaveBeenCalled();
    await fireEvent.click(await view.findByRole("button", { name: "Retry" }));
    const install = await view.findByRole("button", { name: "Install update" });
    expect(invoke).not.toHaveBeenCalledWith("update_install");
    await fireEvent.click(install);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("update_install"));
    expect(confirm).toHaveBeenCalledTimes(2);
    expect(download).toHaveBeenCalledTimes(2);
  });

  it("invalidates a startup action when a manual check replaces the offer", async () => {
    const newRelease = { ...release, version: "10.0.0" };
    const check = vi.fn(() => Promise.resolve<unknown>(newRelease)).mockResolvedValueOnce(release);
    const { download, confirm } = mockStartup(true, check);
    const answer = deferred<string>();
    confirm.mockReturnValueOnce(answer.promise);
    const view = await renderApp();
    const { fireEvent } = view;
    await view.findByRole("button", { name: "Update" });
    const oldAction = view.ui.toasts[0].action!;
    await fireEvent.click(view.getByRole("button", { name: "Settings" }));
    const about = within((await view.findByRole("heading", { name: "About" })).parentElement!);
    const checkButton = about.getByRole<HTMLButtonElement>("button", { name: "Check for updates" });
    await fireEvent.click(checkButton);
    await about.findByText("Version 10.0.0 is ready");
    expect(view.queryByRole("button", { name: "Update" })).toBeNull();
    oldAction.run();
    expect(download).not.toHaveBeenCalled();
    await fireEvent.click(about.getByRole("button", { name: "Install update" }));
    await waitFor(() => expect(confirm).toHaveBeenCalledTimes(1));
    expect(checkButton.disabled).toBe(true);
    expect(check).toHaveBeenCalledTimes(2);
    answer.resolve("Install update");
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("update_install"));
    expect(download).toHaveBeenCalledTimes(1);
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("update_check", { automatic: false });
  });

  it("requires a fresh check after an installer error consumes the pending update", async () => {
    const check = vi.fn(() => Promise.resolve<unknown>(release));
    const { download, install } = mockStartup(true, check);
    install.mockRejectedValueOnce("The update could not be installed.");
    const view = await renderApp();
    const { fireEvent } = view;
    await fireEvent.click(await view.findByRole("button", { name: "Update" }));
    await view.findByText("The update could not be installed.");
    await fireEvent.click(await view.findByRole("button", { name: "Check again" }));
    await view.findByRole("button", { name: "Update" });
    expect(check).toHaveBeenCalledTimes(2);
    expect(download).toHaveBeenCalledTimes(1);
    expect(install).toHaveBeenCalledTimes(1);
  });
});
