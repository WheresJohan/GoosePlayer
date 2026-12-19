import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import { player } from "../lib/player.svelte";
import LibraryView from "./LibraryView.svelte";

vi.mock("../lib/api", () => ({
  api: {
    libraryList: vi.fn(),
    librarySources: vi.fn(),
    libraryOpenScanDue: vi.fn(),
    libraryScan: vi.fn(),
  },
}));
vi.mock("../lib/player.svelte", () => ({ player: { settings: { libraryScanOnOpen: true } } }));

const emptyPage = { rows: [], total: 0 };
const folder = "C:\\fixture";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

describe("Library scan on open", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    player.settings.libraryScanOnOpen = true;
    vi.mocked(api.libraryList).mockResolvedValue(emptyPage);
    vi.mocked(api.librarySources).mockResolvedValue([folder]);
    vi.mocked(api.libraryOpenScanDue).mockResolvedValue(true);
    vi.mocked(api.libraryScan).mockResolvedValue({
      scanned: 1, matched: 0, posters: 0, removed: 0, message: "",
    });
  });
  afterEach(cleanup);

  it.each(["list", "sources"])("scans once when the %s arrives first", async (first) => {
    const list = deferred<typeof emptyPage>();
    const sources = deferred<string[]>();
    vi.mocked(api.libraryList).mockReturnValueOnce(list.promise);
    vi.mocked(api.librarySources).mockReturnValueOnce(sources.promise);
    const { findByText, getByRole } = render(LibraryView);

    if (first === "list") {
      list.resolve(emptyPage);
      const scanButton = getByRole("button", { name: "Scan now" });
      await vi.waitFor(() => expect(scanButton.hasAttribute("disabled")).toBe(false));
    } else {
      sources.resolve([folder]);
      await findByText(folder);
    }
    expect(api.libraryOpenScanDue).not.toHaveBeenCalled();

    if (first === "list") sources.resolve([folder]);
    else list.resolve(emptyPage);
    await findByText("1 files scanned, 0 matched");
    expect(api.libraryOpenScanDue).toHaveBeenCalledTimes(1);
    expect(api.libraryScan).toHaveBeenCalledTimes(1);
  });

  it.each(["disabled", "no sources", "source lookup failed", "not due", "due check failed"])(
    "does not scan automatically when %s",
    async (reason) => {
      if (reason === "disabled") player.settings.libraryScanOnOpen = false;
      if (reason === "no sources") vi.mocked(api.librarySources).mockResolvedValue([]);
      if (reason === "source lookup failed") vi.mocked(api.librarySources).mockRejectedValue(Error());
      if (reason === "not due") vi.mocked(api.libraryOpenScanDue).mockResolvedValue(false);
      if (reason === "due check failed") vi.mocked(api.libraryOpenScanDue).mockRejectedValue(Error());
      render(LibraryView);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(api.libraryOpenScanDue).toHaveBeenCalledTimes(
        reason === "not due" || reason === "due check failed" ? 1 : 0,
      );
      expect(api.libraryScan).not.toHaveBeenCalled();
    },
  );

  it("does not let a closed mount claim a scan when the Library reopens", async () => {
    const oldSources = deferred<string[]>();
    vi.mocked(api.librarySources).mockReturnValueOnce(oldSources.promise);
    const old = render(LibraryView);
    old.unmount();
    const reopened = render(LibraryView);
    oldSources.resolve([folder]);

    await reopened.findByText("1 files scanned, 0 matched");
    expect(api.libraryOpenScanDue).toHaveBeenCalledTimes(1);
    expect(api.libraryScan).toHaveBeenCalledTimes(1);
  });

  it("keeps Scan now available with automatic scanning disabled", async () => {
    player.settings.libraryScanOnOpen = false;
    const view = render(LibraryView);
    await view.findByText(folder);
    await fireEvent.click(view.getByRole("button", { name: "Scan now" }));

    await view.findByText("1 files scanned, 0 matched, 0 posters");
    expect(api.libraryOpenScanDue).not.toHaveBeenCalled();
    expect(api.libraryScan).toHaveBeenCalledTimes(1);
  });
});
