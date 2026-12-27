import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { historyApi, type HistoryEntry } from "../lib/history";
import HistoryPanel from "./HistoryPanel.svelte";

vi.mock("../lib/history", () => ({
  historyApi: { recent: vi.fn(), resume: vi.fn(), clearOne: vi.fn() },
}));
vi.mock("../lib/player.svelte", () => ({
  player: { history: [], queue: [], refreshHistory: vi.fn(async () => true) },
}));

const entry = (id: number, volume: string, position: number): HistoryEntry => ({
  id, source: "V:\\A.mkv", title: "A", kind: "file", position, duration: 120, updated: id, volume,
});

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(historyApi.recent).mockResolvedValue([entry(1, "one", 70), entry(2, "two", 30)]);
  vi.mocked(historyApi.resume).mockResolvedValue(null);
});
afterEach(cleanup);

it("keeps two entries of one path apart: play and remove name the disk", async () => {
  const onresume = vi.fn();
  const view = render(HistoryPanel, { props: { onresume } });
  await fireEvent.click(await view.findByRole("button", { name: /^Play A from 0?0:30$/ }));
  await vi.waitFor(() => expect(onresume).toHaveBeenCalledWith("V:\\A.mkv", 30, "two"));
  expect(historyApi.resume).toHaveBeenCalledWith("V:\\A.mkv", true, "two");

  await fireEvent.click(view.getAllByRole("button", { name: "Remove A from history" })[0]);
  expect(historyApi.clearOne).toHaveBeenCalledWith("V:\\A.mkv", "one");
  await vi.waitFor(() => expect(view.getAllByRole("listitem")).toHaveLength(1));
});
