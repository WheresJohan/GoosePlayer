import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/svelte";

const { clearOne, clear, recent, refreshHistory, playerMock, entries, askOwner } = vi.hoisted(() => {
  const entries = [
    { id: 1, source: "C:\\Media\\A.mkv", title: "A", kind: "file", position: 45, duration: 100, updated: 3 },
    { id: 2, source: "C:\\Media\\B.mkv", title: "B", kind: "file", position: 30, duration: 100, updated: 2 },
    { id: 3, source: "C:\\Media\\Film.mkv", title: "Film", kind: "file", position: 99, duration: 100, updated: 1 },
  ];
  const playerMock = {
    history: [...entries],
    refreshHistory: vi.fn(),
  };
  return {
    clearOne: vi.fn(),
    clear: vi.fn(),
    recent: vi.fn(async (_limit?: number) => entries),
    refreshHistory: playerMock.refreshHistory,
    playerMock,
    entries,
    askOwner: vi.fn(async (_message?: string) => true),
  };
});

vi.mock("../lib/history", () => ({
  historyApi: {
    recent: (limit?: number) => recent(limit),
    inProgress: vi.fn(async () => entries),
    search: vi.fn(async () => entries),
    clear: () => clear(),
    clearOne: (source: string) => clearOne(source),
  },
}));
vi.mock("../lib/confirm", () => ({
  askOwner: (message: string) => askOwner(message),
}));
vi.mock("../lib/state.svelte", () => ({
  notify: vi.fn(),
  openDialog: vi.fn(),
  ui: { showStats: false, dialog: null, popover: null, drawer: false },
}));
vi.mock("../lib/player.svelte", () => ({ player: playerMock }));

import HistoryPanel from "./HistoryPanel.svelte";

afterEach(() => {
  cleanup();
});

beforeEach(() => {
  clearOne.mockReset();
  clear.mockReset();
  recent.mockReset();
  recent.mockImplementation(async () => entries);
  askOwner.mockReset();
  askOwner.mockResolvedValue(true);
  refreshHistory.mockReset();
  refreshHistory.mockResolvedValue(undefined);
  playerMock.history = [...entries];
  entries.splice(0, entries.length, ...[
    { id: 1, source: "C:\\Media\\A.mkv", title: "A", kind: "file", position: 45, duration: 100, updated: 3 },
    { id: 2, source: "C:\\Media\\B.mkv", title: "B", kind: "file", position: 30, duration: 100, updated: 2 },
    { id: 3, source: "C:\\Media\\Film.mkv", title: "Film", kind: "file", position: 99, duration: 100, updated: 1 },
  ]);
});

describe("History panel mutations refresh both views", () => {
  it("removes one row and drops its home tile immediately before refreshing", async () => {
    let answer!: () => void;
    clearOne.mockImplementation(() => new Promise<void>((resolve) => { answer = resolve; }));
    refreshHistory.mockImplementation(() => new Promise<void>(() => undefined));
    const { findByLabelText, queryByLabelText, unmount } = render(HistoryPanel);
    await findByLabelText("Remove A from history");
    (await findByLabelText("Remove A from history")).click();
    await waitFor(() => expect(clearOne).toHaveBeenCalledWith("C:\\Media\\A.mkv"));
    answer();
    await waitFor(() => expect(playerMock.history.some((entry) => entry.source === "C:\\Media\\A.mkv")).toBe(false));
    expect(queryByLabelText("Remove A from history")).toBeNull();
    expect(playerMock.history.map((entry) => entry.title)).toEqual(["B", "Film"]);
    expect(refreshHistory).toHaveBeenCalledTimes(1);
    unmount();
  });

  it("keeps the row and shows the error when removing fails", async () => {
    clearOne.mockRejectedValue(new Error("disk full"));
    const { findByLabelText, findByRole, unmount } = render(HistoryPanel);
    await findByLabelText("Remove A from history");
    (await findByLabelText("Remove A from history")).click();
    await findByRole("alert");
    expect((await findByRole("alert")).textContent).toContain("disk full");
    expect(playerMock.history.map((entry) => entry.title)).toEqual(["A", "B", "Film"]);
    expect(refreshHistory).not.toHaveBeenCalled();
    unmount();
  });

  it("clear all goes through confirmation, clears storage and refreshes both lists", async () => {
    let cleared = false;
    clear.mockImplementation(async () => {
      cleared = true;
    });
    recent.mockImplementation(async () => (cleared ? [] : entries));
    const { findByRole, unmount } = render(HistoryPanel);
    await (await findByRole("button", { name: "Clear all" }));
    (await findByRole("button", { name: "Clear all" })).click();
    await waitFor(() => expect(clear).toHaveBeenCalledTimes(1));
    expect(askOwner).toHaveBeenCalledWith("Clear all play history?");
    await waitFor(() => expect(playerMock.refreshHistory).toHaveBeenCalledTimes(1));
    unmount();
  });

  it("declining clear all changes nothing", async () => {
    askOwner.mockResolvedValue(false);
    const { findByRole, unmount } = render(HistoryPanel);
    await (await findByRole("button", { name: "Clear all" }));
    (await findByRole("button", { name: "Clear all" })).click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(clear).not.toHaveBeenCalled();
    expect(playerMock.history).toHaveLength(3);
    unmount();
  });
});
