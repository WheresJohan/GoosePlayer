import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ theme: async () => "dark" }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import ContextMenu from "./ContextMenu.svelte";
import FolderBrowser from "./FolderBrowser.svelte";
import QueuePanel from "./QueuePanel.svelte";
import { closeContextMenu } from "../lib/contextMenu.svelte";
import { player } from "../lib/player.svelte";
import { queueStore } from "../lib/queueStore";

// jsdom has no layout.
Element.prototype.scrollIntoView = () => undefined;

const labels = () => Array.from(document.querySelectorAll("[role='menuitem']")).map((item) => item.textContent);
const menuItem = (label: string) =>
  Array.from(document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")).find((item) => item.textContent === label)!;

afterEach(() => {
  closeContextMenu();
  cleanup();
  player.queue = [];
  player.queueIndex = -1;
});

describe("drives and tracked folders in the folder browser", () => {
  it("gives them the folder commands, also while a queue exists", async () => {
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "library_sources") return ["C:\\Media"];
      if (command === "browse_recent") return [];
      if (command !== "browse_list") return null;
      return {
        path: "", parent: null, drives: true, more: 0, entries: [],
        places: [{ kind: "drive", label: "Data (D:)", path: "D:\\" }],
      };
    });
    player.queue = [{ path: "C:\\A.mkv", name: "A", duration: null, kind: "file" }];
    render(ContextMenu);
    const { findByRole, findByTitle } = render(FolderBrowser);
    await fireEvent.contextMenu(await findByRole("option"), { button: 2 });
    expect(labels()).toEqual(["Open", "Open in File Explorer"]);
    closeContextMenu();
    await fireEvent.contextMenu(await findByTitle("C:\\Media"), { button: 2 });
    expect(labels()).toEqual(["Open", "Open in File Explorer"]);
  });
});

describe("queue menu occurrence identity", () => {
  const ids = () => queueStore.state.entries.map(entry => entry.uid);
  function setup() {
    mocks.invoke.mockResolvedValue(null);
    const items = ["A", "X", "X"].map(name => ({ path: `C:\\${name}.mkv`, name, duration: null }));
    queueStore.replaceFromPlayback(items, 0, false);
    player.applyStoreQueue(queueStore.state.entries, 0);
    const onplay = vi.fn();
    render(ContextMenu);
    const view = render(QueuePanel, { props: { onplay } });
    const open = () => fireEvent.contextMenu(view.getAllByRole("option")[2], { button: 2 });
    return { open, onplay };
  }

  it("ignores a stale remove after a pending library Play next replaces queue ids", async () => {
    const { open } = setup();
    const target = ids()[2];
    let finish!: () => void;
    mocks.invoke.mockReturnValueOnce(new Promise<string[]>(resolve => { finish = () => resolve([]); }));
    const pending = player.enqueueLibraryItem({ path: "C:\\Y.mkv", name: "Y", duration: null, kind: "library" }, true);
    await open();
    const remove = menuItem("Remove from queue");
    finish();
    expect(await pending).toBe(true);
    await tick();
    expect(player.queue.map(item => item.name)).toEqual(["A", "Y", "X", "X"]);
    const inserted = ids();
    expect(inserted).not.toContain(target);
    expect(remove.isConnected).toBe(true);
    await fireEvent.click(remove);
    expect(ids()).toEqual(inserted);
  });

  it("follows the selected uid when identical rows swap", async () => {
    const { open } = setup();
    const [playing, first] = ids();
    await open();
    await queueStore.reorder(2, 1);
    await fireEvent.click(menuItem("Remove from queue"));
    expect(ids()).toEqual([playing, first]);
  });

  it("leaves the other copy alone after the target disappears", async () => {
    const { open } = setup();
    await open();
    await queueStore.removeAt(2);
    const surviving = ids();
    await fireEvent.click(menuItem("Remove from queue"));
    expect(ids()).toEqual(surviving);
  });

  it.each(["Play now", "Play next", "Remove from queue"])("ignores %s after playback advances to the target", async command => {
    const { open, onplay } = setup();
    const original = ids();
    await open();
    player.queueIndex = 2;
    queueStore.setCurrentIndex(2);
    await fireEvent.click(menuItem(command));
    expect(onplay).not.toHaveBeenCalled();
    expect(ids()).toEqual(original);
    expect(player.queueIndex).toBe(2);
  });
});

describe("the queue menu keeps the keyboard inside the queue", () => {
  function openQueue() {
    player.queue = ["A", "B", "C"].map((name) => ({ path: `C:\\${name}.mkv`, name, duration: null, kind: "file" as const }));
    player.queueIndex = 0;
    mocks.invoke.mockResolvedValue(null);
    render(ContextMenu);
    return render(QueuePanel);
  }
  const focusedRow = () => document.activeElement?.closest("[data-index]")?.querySelector(".queue-title")?.textContent;

  it.each([
    ["Move up", "C"],
    ["Remove from queue", "B"],
  ])("after %s the focus is on row %s", async (command, row) => {
    const view = openQueue();
    const button = view.getByLabelText("Play C now");
    button.focus();
    await fireEvent.contextMenu(button, { button: 0 });
    await fireEvent.click(menuItem(command));
    await tick();
    expect(focusedRow()).toBe(row);
  });

  it("lets Alt+Down move the same item again", async () => {
    player.queueIndex = -1;
    const view = openQueue();
    view.getByLabelText("Play B now").focus();
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowUp", altKey: true });
    await tick();
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowDown", altKey: true });
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowDown", altKey: true });
    await tick();
    expect(player.queue.map((item) => item.name)).toEqual(["A", "C", "B"]);
    expect(focusedRow()).toBe("B");
  });
});
