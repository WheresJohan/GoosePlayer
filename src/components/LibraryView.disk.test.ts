import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type LibraryRow } from "../lib/api";
import { contextMenu } from "../lib/contextMenu.svelte";
import { player } from "../lib/player.svelte";
import { ui } from "../lib/state.svelte";
import LibraryView from "./LibraryView.svelte";

vi.mock("../lib/api", () => ({
  api: { libraryList: vi.fn(), librarySources: vi.fn(), libraryOfflineSources: vi.fn() },
}));
vi.mock("../lib/player.svelte", () => ({
  player: {
    settings: { libraryScanOnOpen: false },
    queue: [{ path: "C:\\Mine.mkv" }],
    libraryOpen: null,
    openPaths: vi.fn(),
    enqueueLibraryItem: vi.fn(),
  },
}));

const row: LibraryRow = {
  id: 1, path: "V:\\A.mkv", title: "A", kind: "film", year: null, tmdbId: null, poster: "",
  size: 1, fileTime: 1, added: 1, watched: false, progress: 0,
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.libraryList).mockResolvedValue({ rows: [row], total: 1 });
  vi.mocked(api.librarySources).mockResolvedValue(["V:\\"]);
  vi.mocked(api.libraryOfflineSources).mockResolvedValue([]);
  vi.mocked(player.openPaths).mockResolvedValue(false);
  vi.mocked(player.enqueueLibraryItem).mockResolvedValue(false);
  player.libraryOpen = null;
  ui.dialog = "library";
});
afterEach(cleanup);

const menuRun = (label: string) =>
  contextMenu.current!.groups.flat().find((entry) => entry.label === label)!.run!();

it.each(["double click", "Enter", "Play", "Play next", "Add to queue"])(
  "%s goes through the disk check, then marks the tile without a scan",
  async (way) => {
    const view = render(LibraryView);
    await view.findByText("1 of 1");
    const tile = view.container.querySelector<HTMLElement>("[data-tile]")!;
    await vi.waitFor(() => expect(api.libraryOfflineSources).toHaveBeenCalledTimes(1));
    expect(tile.classList.contains("away")).toBe(false);
    // The disk changes while the Library is open.
    vi.mocked(api.libraryOfflineSources).mockResolvedValue(["V:\\"]);
    if (way === "double click") await fireEvent.doubleClick(tile);
    else if (way === "Enter") {
      await fireEvent.focus(tile);
      await fireEvent.keyDown(view.getByRole("listbox", { name: "Library" }), { key: "Enter" });
    } else {
      await fireEvent.contextMenu(tile);
      menuRun(way);
    }
    if (way.includes("ueue") || way === "Play next") {
      expect(player.enqueueLibraryItem).toHaveBeenCalledWith(
        expect.objectContaining({ path: row.path, kind: "library" }),
        way === "Play next",
      );
    } else {
      expect(player.libraryOpen).toBe(row.path);
      expect(player.openPaths).toHaveBeenCalledWith([row.path]);
    }
    await vi.waitFor(() => expect(tile.classList.contains("away")).toBe(true));
    expect(ui.dialog).toBe("library");
  },
);
