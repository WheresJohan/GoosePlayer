import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import LibraryView from "./LibraryView.svelte";

// Review #14: Fix match stays bound to the film that opened it, and the
// library tiles carry their watched status from play history.

vi.mock("../lib/api", () => ({
  api: {
    libraryList: vi.fn(),
    librarySources: vi.fn(),
    libraryOpenScanDue: vi.fn(),
    libraryScan: vi.fn(),
    libraryPoster: vi.fn(),
    libraryFindMatch: vi.fn(),
    librarySetMatch: vi.fn(),
    libraryAddSource: vi.fn(),
    libraryRemoveSource: vi.fn(),
  },
}));
vi.mock("../lib/player.svelte", () => ({ player: { settings: { libraryScanOnOpen: false } } }));

const alpha = {
  id: 1,
  path: "C:\\Films\\Alpha.mkv",
  title: "Alpha Wrong",
  kind: "film",
  year: 2001,
  tmdbId: null,
  poster: "",
  size: 10,
  fileTime: 1,
  added: 1,
  watched: true,
  progress: 1,
};
const beta = {
  ...alpha,
  id: 2,
  path: "C:\\Films\\Beta.mkv",
  title: "Beta",
  watched: false,
  progress: 0.5,
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

describe("LibraryView Fix match binding", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.libraryList).mockResolvedValue({ rows: [alpha, beta], total: 2 });
    vi.mocked(api.librarySources).mockResolvedValue(["C:\\Films"]);
    vi.mocked(api.libraryPoster).mockResolvedValue(null);
    vi.mocked(api.librarySetMatch).mockResolvedValue(undefined);
  });
  afterEach(cleanup);

  it("shows watched status and progress on the tiles", async () => {
    const view = render(LibraryView);
    await view.findByText("Alpha Wrong");
    expect(view.container.textContent).toContain("Watched");
    const bar = view.getByRole("progressbar", { name: "Progress for Beta" });
    expect(bar.getAttribute("aria-valuenow")).toBe("50");
  });

  it("applies a pick to the film that opened the editor, not the focused one", async () => {
    const search = deferred<{ id: number; title: string; year: number | null; posterPath: string | null }[]>();
    vi.mocked(api.libraryFindMatch).mockReturnValueOnce(search.promise);
    const view = render(LibraryView);
    await view.findByText("Alpha Wrong");

    const tiles = view.getAllByRole("option");
    await fireEvent.click(tiles[0]);
    await fireEvent.click(view.getByRole("button", { name: "Fix match…" }));
    await fireEvent.click(view.getByRole("button", { name: "Search" }));
    expect(api.libraryFindMatch).toHaveBeenCalledWith("Alpha Wrong", 2001, "film");

    // Focus moves to Beta while the search is still in flight.
    await fireEvent.click(tiles[1]);
    search.resolve([{ id: 99, title: "Alpha Right", year: 1999, posterPath: null }]);

    const pick = await view.findByRole("button", { name: "Alpha Right (1999)" });
    await fireEvent.click(pick);
    await vi.waitFor(() => expect(api.librarySetMatch).toHaveBeenCalledTimes(1));
    expect(api.librarySetMatch).toHaveBeenCalledWith(1, 99, null, "Alpha Right", 1999);
  });

  it("ignores an out-of-order earlier search response", async () => {
    const first = deferred<{ id: number; title: string; year: number | null; posterPath: string | null }[]>();
    const second = deferred<{ id: number; title: string; year: number | null; posterPath: string | null }[]>();
    vi.mocked(api.libraryFindMatch)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const view = render(LibraryView);
    await view.findByText("Alpha Wrong");

    await fireEvent.click(view.getAllByRole("option")[0]);
    await fireEvent.click(view.getByRole("button", { name: "Fix match…" }));
    const searchButton = view.getByRole("button", { name: "Search" });
    await fireEvent.click(searchButton);
    await fireEvent.click(searchButton);

    second.resolve([{ id: 7, title: "Fresh Result", year: 2020, posterPath: null }]);
    await view.findByRole("button", { name: "Fresh Result (2020)" });

    first.resolve([{ id: 8, title: "Stale Result", year: 1990, posterPath: null }]);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(view.queryByRole("button", { name: "Stale Result (1990)" })).toBeNull();
    expect(view.getByRole("button", { name: "Fresh Result (2020)" })).toBeTruthy();
  });
});
