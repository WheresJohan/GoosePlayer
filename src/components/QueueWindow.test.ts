import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import QueuePanel from "./QueuePanel.svelte";
import { player } from "../lib/player.svelte";
import { queueStore } from "../lib/queueStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));

function setup(current: number) {
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  const items = Array.from({ length: 5000 }, (_, i) => {
    const path = i % 5 ? String(i) : "duplicate";
    return { path, name: path, duration: 80 };
  });
  queueStore.replaceFromPlayback(items, current, false);
  player.applyStoreQueue(queueStore.state.entries, current);
  const sheet = document.createElement("div");
  sheet.className = "sheet";
  document.body.append(sheet);
  Object.defineProperty(sheet, "clientHeight", { value: 540 });
  const view = render(QueuePanel, { target: sheet });
  const list = view.getByRole("listbox");
  list.getBoundingClientRect = () => new DOMRect(0, 100 - sheet.scrollTop, 700, 270000);
  const row = (i: number) => list.querySelector<HTMLElement>(`[data-index="${i}"]`);
  const scroll = async (i: number) => {
    sheet.scrollTop = 100 + i * 54;
    await fireEvent.scroll(sheet);
  };
  return { sheet, list, row, scroll, view };
}

afterEach(() => {
  cleanup();
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

it("mounts a bounded window, follows current on open and navigates to either end", async () => {
  const { list, row, view, scroll } = setup(2500);
  await waitFor(() => expect(row(2500)?.getAttribute("aria-selected")).toBe("true"));
  expect(row(2500)?.getAttribute("aria-posinset")).toBe("2501");
  expect(row(2500)?.getAttribute("aria-setsize")).toBe("5000");
  await scroll(3800);
  expect(row(2500)).toBeNull();
  expect(list.children.length).toBeLessThanOrEqual(19);
  await fireEvent.click(view.getByRole("button", { name: "Go to current" }));
  expect(row(2500)?.contains(document.activeElement)).toBe(true);
  for (const [key, index] of [["End", 4999], ["PageUp", 4989], ["Home", 0], ["ArrowDown", 1]] as const) {
    await fireEvent.keyDown(document.activeElement!, { key });
    await waitFor(() => expect(row(index)?.contains(document.activeElement)).toBe(true));
  }
});

it("pins native focus and tracks duplicate IDs across moves, shuffle and removal", async () => {
  const { list, row, scroll } = setup(25);
  await waitFor(() => expect(row(25)).toBeTruthy());
  const current = row(25)!;
  const copy = row(30)!;
  const uid = copy.dataset.uid;
  copy.querySelector("button")!.focus();
  await scroll(4000);
  expect(copy.isConnected).toBe(true);
  expect(list.children.length).toBeLessThanOrEqual(20);
  await queueStore.reorder(30, 0);
  await waitFor(() => expect(row(0)).toBe(copy));
  expect(copy.contains(document.activeElement)).toBe(true);
  await queueStore.shuffleUpcoming();
  await queueStore.removeAt(1);
  expect(row(0)?.dataset.uid).toBe(uid);
  await scroll(22);
  expect(row(25)?.dataset.uid).toBe(current.dataset.uid);
  expect(player.queueIndex).toBe(25);
  expect(new Set(queueStore.state.entries.map(entry => entry.uid)).size).toBe(4999);
});

it("keeps the captured source mounted across a long drag and drops on the exact occurrence", async () => {
  const { row, scroll, list } = setup(2);
  const source = row(5)!;
  const uid = source.dataset.uid;
  Object.defineProperty(source, "setPointerCapture", { value: vi.fn() });
  const mouse = { pointerId: 2, pointerType: "mouse", button: 0 };
  await fireEvent.pointerDown(source, { ...mouse, clientY: 120 });
  await scroll(4100);
  expect(source.isConnected).toBe(true);
  expect(list.children.length).toBeLessThanOrEqual(20);
  Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => row(4105) });
  try {
    await fireEvent.pointerUp(source, { ...mouse, clientY: 300 });
    expect(row(4105)?.dataset.uid).toBe(uid);
    expect(player.queueIndex).toBe(2);
  } finally {
    Reflect.deleteProperty(document, "elementFromPoint");
  }
});

it("does not attach a late thumbnail to the next viewport", async () => {
  const callbacks = new Map<Element, () => void>();
  vi.stubGlobal("IntersectionObserver", class {
    constructor(private callback: (entries: { isIntersecting: boolean }[]) => void) {}
    observe(node: Element) { callbacks.set(node, () => this.callback([{ isIntersecting: true }])); }
    disconnect() {}
  });
  const { api } = await import("../lib/api");
  let finish!: (url: string) => void;
  const frame = vi.spyOn(api, "thumbAt")
    .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockResolvedValue("new-frame");
  const { row, scroll } = setup(1);
  const oldImage = row(1)!.querySelector("img")!;
  callbacks.get(oldImage)!();
  await waitFor(() => expect(frame).toHaveBeenCalledWith("1", 8));
  await scroll(3000);
  const newImage = row(3001)!.querySelector("img")!;
  callbacks.get(newImage)!();
  finish("old-frame");
  await waitFor(() => expect(newImage.getAttribute("src")).toBe("new-frame"));
  expect(oldImage.isConnected).toBe(false);
  expect(oldImage.hasAttribute("src")).toBe(false);
  expect(frame).toHaveBeenLastCalledWith("3001", 8);
});

it("keeps a deep viewport while shuffling only the suffix, then disables Shuffle near the end", async () => {
  const { row, scroll, view } = setup(2000);
  const button = view.getByRole("button", { name: "Shuffle" });
  const ids = () => queueStore.state.entries.map(entry => entry.uid);
  const before = ids();
  await waitFor(() => expect(row(2000)).toBeTruthy());
  await scroll(4200);
  expect(row(2000)).toBeNull();
  await fireEvent.click(button);
  expect(row(2000)).toBeNull();
  expect(row(4200)).toBeTruthy();
  expect(ids().slice(0, 2001)).toEqual(before.slice(0, 2001));
  expect(ids().slice(2001)).not.toEqual(before.slice(2001));
  expect(new Set(ids())).toEqual(new Set(before));
  player.queueIndex = 4998;
  await waitFor(() => expect(button).toHaveProperty("disabled", true));
  await waitFor(() => expect(row(4998)?.getAttribute("aria-selected")).toBe("true"));
});
