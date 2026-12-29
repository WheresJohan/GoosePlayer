import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import ContextMenu from "./ContextMenu.svelte";
import QueuePanel from "./QueuePanel.svelte";
import { player } from "../lib/player.svelte";
import { queueStore } from "../lib/queueStore";
import { api } from "../lib/api";
import type { QueueItem } from "../lib/types";

const invoke = vi.hoisted(() => vi.fn(async (_name: string, _args: unknown) => null));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function setup(paths: string[], index: number, kinds: QueueItem["kind"][] = []) {
  queueStore.replaceFromPlayback(paths.map((path, i) => ({ path, name: path, duration: 120, kind: kinds[i] })), index, false);
  player.applyStoreQueue(queueStore.state.entries, index);
  render(ContextMenu);
  return render(QueuePanel);
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  invoke.mockClear();
});

it.each([1, 3])("moves occurrence %i to the top without changing playback", async index => {
  const view = setup(["first", "copy", "next", "copy"], 1);
  const ids = () => queueStore.state.entries.map(item => item.uid);
  const expected = ids();
  const playing = expected[1];
  expected.unshift(...expected.splice(index, 1));
  const origin = view.getAllByRole("option")[index].querySelector<HTMLButtonElement>("button:not(:disabled)")!;
  origin.focus();
  await fireEvent.contextMenu(origin, { button: index === 1 ? 0 : 2 });
  await fireEvent.click(view.getByRole("menuitem", { name: "To top" }));
  expect(ids()).toEqual(expected);
  expect(view.getAllByRole("option")[0].contains(document.activeElement)).toBe(true);
  expect(ids()[player.queueIndex]).toBe(playing);
  expect(player.nextName).toBe(index === 1 ? "first" : "next");
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("queue_set", {
    items: player.queue.map(item => expect.objectContaining({ source: item.path })),
  });
});

function observePreviews() {
  const show: (() => void)[] = [];
  vi.stubGlobal("IntersectionObserver", class {
    constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
      show.push(() => callback([{ isIntersecting: true }]));
    }
    observe() {}
    disconnect() {}
  });
  return show;
}

it("loads visible previews once, skipping links and tolerating unavailable frames", async () => {
  const show = observePreviews();
  const frame = vi.spyOn(api, "thumbAt").mockRejectedValueOnce(Error("missing")).mockResolvedValue("frame");
  const view = setup(["missing", "local", "local", "https://example.org/movie"], 0);
  expect(frame).not.toHaveBeenCalled();
  show.forEach(enter => enter());
  await waitFor(() => expect(view.container.querySelectorAll("img[src]")).toHaveLength(2));
  expect(frame).toHaveBeenCalledTimes(2);
});

it("keeps previews of direct opens separate from unavailable library and disk entries at the same path", async () => {
  const show = observePreviews();
  const path = "R:/Films/movie.mkv";
  const offline = vi.spyOn(api, "libraryOfflineSources").mockResolvedValue(["R:/Films"]);
  const disks = vi.spyOn(api, "sourceDisks").mockResolvedValue(["replacement"]);
  const frame = vi.spyOn(api, "thumbAt").mockResolvedValue("frame");
  const view = setup([path, path, path, path], 0, ["file", "library", "disk:original", "disk:replacement"]);
  const images = view.container.querySelectorAll("img");
  show.forEach(enter => enter());
  await waitFor(() => expect(images[3].getAttribute("src")).toBe("frame"));
  expect(offline).toHaveBeenCalledWith(path);
  expect(disks).toHaveBeenCalledWith([path]);
  expect(Array.from(images, image => image.getAttribute("src"))).toEqual(["frame", null, null, "frame"]);
  expect(frame).toHaveBeenCalledTimes(2);
});

it("rechecks library availability before using a cached frame and skips failed checks", async () => {
  const show = observePreviews();
  const path = "R:/Films/movie.mkv";
  let online = true;
  vi.spyOn(api, "libraryOfflineSources").mockImplementation(async source => {
    if (source !== path) throw Error("check failed");
    return online ? [] : ["R:/Films"];
  });
  const frame = vi.spyOn(api, "thumbAt").mockResolvedValue("frame");
  const view = setup([path, path, "R:/other.mkv", "last"], 0, ["library", "library", "library", "file"]);
  const images = view.container.querySelectorAll("img");
  show[0]();
  await waitFor(() => expect(images[0].getAttribute("src")).toBe("frame"));
  online = false;
  show.slice(1).forEach(enter => enter());
  await waitFor(() => expect(images[3].getAttribute("src")).toBe("frame"));
  expect(images[1].hasAttribute("src")).toBe(false);
  expect(images[2].hasAttribute("src")).toBe(false);
  expect(frame).toHaveBeenCalledTimes(2);
});

it("discards a library frame if the disk changes during generation", async () => {
  const show = observePreviews();
  let online = true;
  vi.spyOn(api, "libraryOfflineSources").mockImplementation(async () => online ? [] : ["R:/Films"]);
  vi.spyOn(api, "thumbAt").mockImplementation(async () => {
    online = false;
    return "frame";
  });
  const view = setup(["R:/Films/movie.mkv", "last"], 0, ["library", "file"]);
  const images = view.container.querySelectorAll("img");
  show.forEach(enter => enter());
  await waitFor(() => expect(images[1].getAttribute("src")).toBe("frame"));
  expect(images[0].hasAttribute("src")).toBe(false);
});
