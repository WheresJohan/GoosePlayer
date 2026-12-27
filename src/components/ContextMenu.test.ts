import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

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
import HistoryPanel from "./HistoryPanel.svelte";
import LibraryView from "./LibraryView.svelte";
import QueuePanel from "./QueuePanel.svelte";
import { closeContextMenu, openContextMenu } from "../lib/contextMenu.svelte";
import type { HistoryEntry } from "../lib/history";
import { player } from "../lib/player.svelte";
import { ui } from "../lib/state.svelte";

const entry = (id: number, folder: string): HistoryEntry => ({
  id, source: `C:\\${folder}\\Same.mkv`, title: "Same", kind: "file", position: 30, duration: 100, updated: id,
});
let stored: HistoryEntry[];
let removeFails: boolean;
const called = (command: string) => mocks.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
const labels = () => Array.from(document.querySelectorAll("[role='menuitem']")).map((item) => item.textContent);
const menuItem = (label: string) =>
  Array.from(document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")).find((item) => item.textContent === label)!;
const rightClick = (target: Element) => fireEvent.contextMenu(target, { button: 2, clientX: 20, clientY: 20 });

// jsdom has no layout.
Element.prototype.scrollIntoView = () => undefined;

beforeEach(() => {
  stored = [entry(1, "One"), entry(2, "Two"), entry(3, "Three")];
  removeFails = false;
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (command: string, args?: { id: number }) => {
    if (command === "history_recent" || command === "history_in_progress") return [...stored];
    if (command === "history_remove_recent") {
      if (removeFails) throw new Error("disk full");
      stored = stored.filter((item) => item.id !== args!.id);
      return null;
    }
    if (command === "browse_list") {
      return {
        path: "C:\\Media", parent: "C:\\", drives: false, more: 0, places: [],
        entries: [
          { name: "Nested", path: "C:\\Media\\Nested", kind: "folder", size: 0, modified: 0 },
          { name: "A.mkv", path: "C:\\Media\\A.mkv", kind: "media", size: 1, modified: 0 },
          { name: "B.mkv", path: "C:\\Media\\B.mkv", kind: "media", size: 1, modified: 0 },
        ],
      };
    }
    if (command === "library_list") {
      return {
        total: 2,
        rows: ["A", "B"].map((title, id) => ({
          id, path: `C:\\Media\\${title}.mkv`, title, kind: "film", year: null, poster: "", watched: false, progress: 0,
        })),
      };
    }
    if (command === "browse_recent" || command === "library_sources") return [];
    return null;
  });
  player.queue = [];
  player.queueIndex = -1;
  player.history = [...stored];
  ui.toasts = [];
});
afterEach(() => {
  closeContextMenu();
  cleanup();
});

describe("the menu itself", () => {
  async function openOn(groups: Parameters<typeof openContextMenu>[2]) {
    const view = render(ContextMenu);
    const target = document.body.appendChild(document.createElement("button"));
    target.addEventListener("contextmenu", (event) => openContextMenu(event, "B", groups));
    target.focus();
    await rightClick(target);
    await tick();
    return { ...view, target };
  }

  it("moves with the arrows, skips disabled commands and gives the focus back", async () => {
    const run = vi.fn();
    const shortcut = vi.fn();
    window.addEventListener("keydown", shortcut);
    const { target } = await openOn([
      [{ label: "One", run }, { label: "Two", run, disabled: true }],
      [{ label: "Three", run }],
    ]);
    expect(document.activeElement).toBe(menuItem("One"));
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(menuItem("Three"));
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(menuItem("One"));
    await fireEvent.keyDown(document.activeElement!, { key: "End" });
    expect(document.activeElement).toBe(menuItem("Three"));
    await fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    expect(labels()).toEqual([]);
    expect(document.activeElement).toBe(target);
    expect(run).not.toHaveBeenCalled();
    expect(shortcut).not.toHaveBeenCalled();
    window.removeEventListener("keydown", shortcut);
    target.remove();
  });

  it.each(["click", "wheel", "blur", "resize", "Tab"])("closes on %s without running a command", async (how) => {
    const run = vi.fn();
    const { target } = await openOn([[{ label: "One", run }]]);
    if (how === "click") await fireEvent.click(document.querySelector(".menu-layer")!);
    else if (how === "wheel") await fireEvent.wheel(document.querySelector(".menu-layer")!);
    else if (how === "Tab") await fireEvent.keyDown(document.activeElement!, { key: "Tab" });
    else await fireEvent(window, new Event(how));
    expect(labels()).toEqual([]);
    expect(run).not.toHaveBeenCalled();
    target.remove();
  });
});

describe("Remove from Recent", () => {
  async function openHistory() {
    render(ContextMenu);
    const { container } = render(HistoryPanel);
    await waitFor(() => expect(container.querySelectorAll(".history-item")).toHaveLength(3));
    return Array.from(container.querySelectorAll<HTMLElement>(".history-item"));
  }

  it("removes only the right-clicked one of several same-named entries", async () => {
    const rows = await openHistory();
    rows[1].querySelector<HTMLElement>("button")!.focus();
    await rightClick(rows[1]);
    expect(labels()).toEqual(["Resume", "Show in folder", "Remove from Recent"]);
    await fireEvent.click(menuItem("Remove from Recent"));
    await waitFor(() => expect(document.querySelectorAll(".history-item")).toHaveLength(2));
    expect(called("history_remove_recent")).toEqual([{ id: 2 }]);
    // The destructive clear, which forgets the resume point, is not used.
    expect(called("history_clear_one")).toEqual([]);
    expect(player.history.map((item) => item.id)).toEqual([1, 3]);
    const left = document.querySelectorAll(".history-item");
    expect(left[1].querySelector(".history-title")!.getAttribute("title")).toBe("C:\\Three\\Same.mkv");
    await waitFor(() => expect(document.activeElement).toBe(left[1].querySelector("button")));
  });

  it("keeps the entry and says so when the removal fails", async () => {
    removeFails = true;
    const rows = await openHistory();
    await rightClick(rows[0]);
    await fireEvent.click(menuItem("Remove from Recent"));
    await waitFor(() => expect(ui.toasts.at(-1)?.text).toContain("disk full"));
    expect(document.querySelectorAll(".history-item")).toHaveLength(3);
    expect(player.history).toHaveLength(3);
  });
});

describe("menus act on the right-clicked item", () => {
  it("gives folders and files their own commands and opens the clicked file", async () => {
    const openPaths = vi.spyOn(player, "openPaths").mockResolvedValue(true);
    render(ContextMenu);
    const { findByTitle } = render(FolderBrowser);
    const a = await findByTitle(/A\.mkv/);
    await fireEvent.click(a);
    await rightClick(await findByTitle(/Nested/));
    expect(labels()).toEqual(["Open", "Open in File Explorer"]);
    closeContextMenu();
    await rightClick(await findByTitle(/B\.mkv/));
    expect(labels()).toEqual(["Play", "Show in folder"]);
    await fireEvent.click(menuItem("Play"));
    expect(openPaths.mock.calls).toEqual([[["C:\\Media\\B.mkv"]]]);
  });

  it("uses the highlighted row for the menu key on the list", async () => {
    render(ContextMenu);
    const { findByRole, findByTitle } = render(FolderBrowser);
    await findByTitle(/A\.mkv/);
    const list = await findByRole("listbox");
    await fireEvent.keyDown(list, { key: "ArrowDown" });
    await fireEvent.contextMenu(list, { button: 0 });
    expect(document.querySelector("[role='menu']")!.getAttribute("aria-label")).toBe("Actions for A.mkv");
  });

  it("fixes the match of the clicked library item, not the selected one", async () => {
    render(ContextMenu);
    const { findByTitle, getByLabelText } = render(LibraryView);
    await fireEvent.click(await findByTitle(/^A\b/));
    await rightClick(await findByTitle(/^B\b/));
    await fireEvent.click(menuItem("Fix match…"));
    expect((getByLabelText("Title to look for") as HTMLInputElement).value).toBe("B");
  });

  it("offers no impossible queue moves and follows an item that moved", async () => {
    player.queue = ["A", "B", "C"].map((name) => ({ path: `C:\\${name}.mkv`, name, duration: null, kind: "file" as const }));
    player.queueIndex = 0;
    const remove = vi.spyOn(player, "removeQueueIndex").mockImplementation(() => undefined);
    render(ContextMenu);
    const { container } = render(QueuePanel);
    const rows = container.querySelectorAll(".queue-item");
    await rightClick(rows[0]);
    for (const label of ["Play now", "Play next", "Move up", "Remove from queue"]) {
      expect(menuItem(label).disabled).toBe(true);
    }
    expect(menuItem("Move down").disabled).toBe(false);
    closeContextMenu();
    await rightClick(rows[2]);
    player.queue = [player.queue[0], player.queue[2], player.queue[1]];
    await fireEvent.click(menuItem("Remove from queue"));
    expect(remove).toHaveBeenCalledWith(1);
  });
});
