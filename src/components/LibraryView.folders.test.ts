import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type LibraryRow } from "../lib/api";
import { player } from "../lib/player.svelte";
import { ui } from "../lib/state.svelte";
import LibraryView from "./LibraryView.svelte";

vi.mock("../lib/api", () => ({
  api: {
    libraryList: vi.fn(),
    librarySources: vi.fn(),
    libraryOfflineSources: vi.fn(),
    libraryScan: vi.fn(),
    libraryAddSource: vi.fn(),
    libraryRemoveSource: vi.fn(),
  },
}));
vi.mock("../lib/player.svelte", () => ({
  player: { settings: { libraryScanOnOpen: false }, openPaths: vi.fn() },
}));

const film = (id: number, path: string): LibraryRow => ({
  id, path, title: "Same", kind: "film", year: null, tmdbId: null, poster: "",
  size: 1, fileTime: 1, added: 1, watched: false, progress: 0,
});

const tilesOf = (container: HTMLElement) => {
  const tiles = [...container.querySelectorAll<HTMLElement>("[data-tile]")];
  expect(tiles).toHaveLength(2);
  return tiles;
};

describe("LibraryView tracked folders", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.libraryList).mockResolvedValue({
      rows: [film(1, "C:\\A\\Same.mkv"), film(2, "D:\\B\\Same.mkv")], total: 2,
    });
    vi.mocked(api.librarySources).mockResolvedValue(["C:\\A", "D:\\B"]);
    vi.mocked(api.libraryOfflineSources).mockResolvedValue(["D:\\B"]);
    vi.mocked(api.libraryScan).mockResolvedValue({ scanned: 1, matched: 0, posters: 0, removed: 0, message: "" });
    ui.dialog = "library";
    ui.folderStart = null;
  });
  afterEach(cleanup);

  it("tells same-named files apart and opens the chosen path", async () => {
    vi.mocked(player.openPaths).mockResolvedValue(true);
    const view = render(LibraryView);
    const tiles = await vi.waitFor(() => tilesOf(view.container));
    expect(tiles[0].textContent).toContain("C:\\A");
    expect(tiles[1].textContent).toContain("D:\\B");
    await fireEvent.doubleClick(tiles[1]);
    expect(player.openPaths).toHaveBeenCalledWith(["D:\\B\\Same.mkv"]);
    await vi.waitFor(() => expect(ui.dialog).toBeNull());
  });

  it("marks a disconnected folder, keeps it listed, and stays open when its file fails", async () => {
    vi.mocked(player.openPaths).mockResolvedValue(false);
    const view = render(LibraryView);
    await view.findByText("Not connected");
    const tiles = tilesOf(view.container);
    expect(tiles.map((tile) => tile.classList.contains("away"))).toEqual([false, true]);
    await fireEvent.doubleClick(tiles[1]);
    expect(ui.dialog).toBe("library");
  });

  it("untracks with a plain button and says the files stay", async () => {
    vi.mocked(api.libraryRemoveSource).mockResolvedValue(["D:\\B"]);
    const view = render(LibraryView);
    await fireEvent.click(await view.findByRole("button", { name: "Untrack folder C:\\A" }));
    expect(api.libraryRemoveSource).toHaveBeenCalledWith("C:\\A");
    await view.findByText("C:\\A is no longer tracked. Its files are still on disk.");
    expect(view.queryByRole("button", { name: "Untrack folder C:\\A" })).toBeNull();
    view.getByRole("button", { name: "Untrack folder D:\\B" });
  });

  it("browses a tracked folder", async () => {
    const view = render(LibraryView);
    await fireEvent.click(await view.findByRole("button", { name: "Browse D:\\B" }));
    expect(ui.dialog).toBe("folders");
    expect(ui.folderStart).toBe("D:\\B");
  });

  it("scans after an add, not after a cancelled dialog, and shows a refusal", async () => {
    const view = render(LibraryView);
    await view.findByText("Not connected");
    const add = view.getByRole("button", { name: "Add a folder…" });
    vi.mocked(api.libraryAddSource).mockResolvedValueOnce(["C:\\A", "D:\\B"]);
    await fireEvent.click(add);
    expect(api.libraryScan).not.toHaveBeenCalled();
    vi.mocked(api.libraryAddSource).mockRejectedValueOnce("That folder is already in the library.");
    await fireEvent.click(add);
    await view.findByText("That folder is already in the library.");
    vi.mocked(api.libraryAddSource).mockResolvedValueOnce(["C:\\A", "D:\\B", "E:\\C"]);
    await fireEvent.click(add);
    await vi.waitFor(() => expect(api.libraryScan).toHaveBeenCalledTimes(1));
  });
});
