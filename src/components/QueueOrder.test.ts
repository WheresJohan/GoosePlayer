import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import QueuePanel from "./QueuePanel.svelte";
import { player } from "../lib/player.svelte";
import { queueStore } from "../lib/queueStore";

const invoke = vi.hoisted(() => vi.fn(async () => null));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function setup(paths: string[], index: number) {
  const items = paths.map((path) => ({ path, name: path, duration: 120 }));
  queueStore.replaceFromPlayback(items, index, false);
  player.applyStoreQueue(queueStore.state.entries, index);
  return render(QueuePanel);
}

afterEach(() => {
  cleanup();
  invoke.mockClear();
  Reflect.deleteProperty(document, "elementFromPoint");
});

it.each([[], ["a"], ["a", "b"]].map(paths => ({ paths })))("disables shuffle for $paths", async ({ paths }) => {
  const view = setup(paths, paths.length ? 0 : -1);
  expect(view.getByRole("button", { name: "Shuffle" })).toHaveProperty("disabled", true);
  await queueStore.shuffleUpcoming();
  expect(invoke).not.toHaveBeenCalled();
});

it("shuffles only upcoming occurrences and persists once without starting playback", async () => {
  const view = setup(["a", "a", "b", "c"], 1);
  const ids = () => queueStore.state.entries.map(item => item.uid);
  const [past, current, b, c] = ids();
  await fireEvent.click(view.getByRole("button", { name: "Shuffle" }));
  expect(ids()).toEqual([past, current, c, b]);
  expect(player.queueIndex).toBe(1);
  expect(player.nextName).toBe("c");
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("queue_set", expect.anything());
});

it("moves rows on captured pointer release without a native drop", async () => {
  const view = setup(["a", "b", "c"], 0);
  const rows = view.getAllByRole("option");
  const capture = vi.fn();
  Object.defineProperty(rows[2], "setPointerCapture", { value: capture });
  const hit = vi.fn(() => rows[1]);
  Object.defineProperty(document, "elementFromPoint", { value: hit, configurable: true });
  const mouse = { pointerId: 3, pointerType: "mouse", button: 0 };
  await fireEvent.pointerDown(rows[2], { ...mouse, clientY: 100 });
  await fireEvent.pointerUp(rows[2], { ...mouse, clientY: 50 });
  expect(capture).toHaveBeenCalledWith(3);
  expect(hit).toHaveBeenCalled();
  expect(player.nextName).toBe("c");
  expect(player.queue.map(item => item.path)).toEqual(["a", "c", "b"]);
});

it("keeps keyboard focus on the moved item across both directions", async () => {
  const view = setup(["a", "b", "c", "d"], 0);
  const button = () => view.getByRole("button", { name: "Play c now" });
  button().focus();
  await fireEvent.keyDown(button(), { key: "ArrowUp", altKey: true });
  expect(player.nextName).toBe("c");
  expect(document.activeElement).toBe(button());
  await fireEvent.keyDown(button(), { key: "ArrowDown", altKey: true });
  expect(player.nextName).toBe("b");
  expect(document.activeElement).toBe(button());
});
