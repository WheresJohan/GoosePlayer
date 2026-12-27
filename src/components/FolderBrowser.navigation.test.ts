import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type BrowseListing, type Place } from "../lib/api";
import { player } from "../lib/player.svelte";
import { ui } from "../lib/state.svelte";
import FolderBrowser from "./FolderBrowser.svelte";

vi.mock("../lib/api", () => ({
  api: {
    browseList: vi.fn(),
    browseRecent: vi.fn(),
    librarySources: vi.fn(),
    libraryTrackFolder: vi.fn(),
    libraryRemoveSource: vi.fn(),
  },
}));
vi.mock("../lib/player.svelte", () => ({ player: { openPaths: vi.fn(), openPath: vi.fn() } }));

const places: Place[] = [{ kind: "drive", label: "C: Disk", path: "C:\\" }];
const entry = (path: string, kind: "folder" | "media") => ({
  name: path.split("\\").pop()!, path, kind, size: 5, modified: 0,
});
const folder = (path: string, parent: string | null, entries: BrowseListing["entries"]): BrowseListing => ({
  path, parent, entries, more: 0, drives: false, places,
});
const disk: Record<string, BrowseListing> = {
  "": { ...folder("", null, []), drives: true },
  "C:\\": folder("C:\\", null, [entry("C:\\A", "folder"), entry("C:\\B", "folder"), entry("C:\\Gone", "folder")]),
  "C:\\A": folder("C:\\A", "C:\\", [entry("C:\\A\\Same.mkv", "media")]),
  "C:\\B": folder("C:\\B", "C:\\", [entry("C:\\B\\Empty", "folder"), entry("C:\\B\\Same.mkv", "media")]),
  "C:\\B\\Empty": folder("C:\\B\\Empty", "C:\\B", []),
};

describe("FolderBrowser navigation", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.browseList).mockImplementation(async (path) => {
      const answer = disk[path ?? ""];
      if (!answer) throw "That drive is not connected.";
      return answer;
    });
    vi.mocked(api.browseRecent).mockResolvedValue([]);
    vi.mocked(api.librarySources).mockResolvedValue([]);
    vi.mocked(player.openPaths).mockResolvedValue(true);
    ui.dialog = "folders";
    ui.folderStart = null;
    ui.toasts = [];
  });
  afterEach(cleanup);

  const show = async () => {
    const view = render(FolderBrowser);
    const row = (name: string) => view.findByRole("option", { name: new RegExp(`^${name}`) });
    const current = () => view.container.querySelector('[aria-current="location"]')?.textContent;
    const into = async (...names: string[]) => {
      for (const name of names) await fireEvent.doubleClick(await row(name));
    };
    await row("C: Disk");
    return { view, row, current, into };
  };

  it("goes into a nested empty folder, back out, and plays the file of the open folder", async () => {
    const { view, row, current, into } = await show();
    await into("C: Disk", "B", "Empty");
    await view.findByText(/Nothing to play here/);
    expect(current()).toBe("Empty");

    await fireEvent.click(view.getByRole("button", { name: "Go up one folder" }));
    expect((await row("Empty")).getAttribute("aria-selected")).toBe("true");
    expect(current()).toBe("B");

    await into("Same.mkv");
    expect(player.openPaths).toHaveBeenCalledWith(["C:\\B\\Same.mkv"]);
    await vi.waitFor(() => expect(ui.dialog).toBeNull());
  });

  it("walks back to This PC and forward again, crumbs included", async () => {
    const { view, row, current, into } = await show();
    await into("C: Disk", "A");
    await row("Same.mkv");
    await fireEvent.click(view.getByRole("button", { name: "C:\\" }));
    await row("Gone");
    const back = view.getByRole("button", { name: "Back" });
    await fireEvent.click(back);
    await vi.waitFor(() => expect(current()).toBe("A"));
    await fireEvent.click(back);
    await vi.waitFor(() => expect(current()).toBe("C:\\"));
    await fireEvent.click(back);
    await row("C: Disk");
    expect(back.hasAttribute("disabled")).toBe(true);
    await fireEvent.click(view.getByRole("button", { name: "Forward" }));
    await vi.waitFor(() => expect(current()).toBe("C:\\"));
  });

  it("names a folder that will not open, stays put, and tries again", async () => {
    const { view, row, current, into } = await show();
    await into("C: Disk", "Gone");
    const alert = await view.findByRole("alert");
    expect(alert.textContent).toContain("C:\\Gone");
    expect(alert.textContent).toContain("not connected");
    expect(current()).toBe("C:\\");

    disk["C:\\Gone"] = folder("C:\\Gone", "C:\\", []);
    await fireEvent.click(view.getByRole("button", { name: "Try again" }));
    await vi.waitFor(() => expect(current()).toBe("Gone"));
    expect(view.queryByRole("alert")).toBeNull();
    delete disk["C:\\Gone"];
    await fireEvent.click(view.getByRole("button", { name: "Back" }));
    await row("Gone");
  });

  it("opens at a library folder, and falls back to the drives when it is offline", async () => {
    ui.folderStart = "E:\\Films";
    const { view, row } = await show();
    expect(view.getByRole("alert").textContent).toContain("E:\\Films");
    await row("C: Disk");
    expect(ui.folderStart).toBeNull();
  });

  it("lets a later choice win over a slow folder", async () => {
    const { view, current, into } = await show();
    let slow!: (value: BrowseListing) => void;
    vi.mocked(api.browseList).mockImplementationOnce(() => new Promise((done) => (slow = done)));
    await into("C: Disk");
    await fireEvent.click(view.getByTitle("C:\\"));
    await vi.waitFor(() => expect(current()).toBe("C:\\"));
    slow(disk["C:\\A"]);
    await Promise.resolve();
    expect(current()).toBe("C:\\");
  });

  it("adds the open folder to the library and untracks it from the same place", async () => {
    vi.mocked(api.libraryTrackFolder).mockResolvedValue(["C:\\B"]);
    vi.mocked(api.libraryRemoveSource).mockResolvedValue([]);
    const { view, into, current } = await show();
    await into("C: Disk", "B");
    await vi.waitFor(() => expect(current()).toBe("B"));
    await fireEvent.click(view.getByRole("button", { name: "Add to library" }));
    expect(api.libraryTrackFolder).toHaveBeenCalledWith("C:\\B");
    const untrack = await view.findByRole("button", { name: "Untrack folder" });

    await into("Empty");
    await view.findByText("In the library");
    await fireEvent.click(view.getByRole("button", { name: "Up" }));
    await fireEvent.click(await view.findByRole("button", { name: "Untrack folder" }));
    expect(api.libraryRemoveSource).toHaveBeenCalledWith("C:\\B");
    await view.findByRole("button", { name: "Add to library" });
    expect(untrack).toBeTruthy();
  });
});
