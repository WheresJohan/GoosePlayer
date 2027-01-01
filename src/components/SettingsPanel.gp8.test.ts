import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import { player } from "../lib/player.svelte";
import SettingsPanel from "./SettingsPanel.svelte";
import SubtitlePopover from "./SubtitlePopover.svelte";

vi.mock("../lib/api", () => ({
  api: {
    tmdbStatus: async () => ({ keySet: false }),
    ytToolsStatus: async () => null,
    linkTypeStatus: async () => false,
    osStatus: async () => null,
  },
}));

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  document.querySelector(".dock")?.remove();
});

it("navigates vertically and saves wheel inversion through player settings", async () => {
  const save = vi.spyOn(player, "patchSettings").mockImplementation(() => {});
  const view = render(SettingsPanel);
  const tabs = view.getAllByRole("tab");
  expect(view.getByRole("tablist").getAttribute("aria-orientation")).toBe("vertical");
  await fireEvent.keyDown(tabs[0], { key: "ArrowDown" });
  expect(document.activeElement).toBe(tabs[1]);
  await fireEvent.keyDown(tabs[1], { key: "ArrowUp" });
  expect(document.activeElement).toBe(tabs[0]);
  await fireEvent.click(view.getByRole("switch", { name: "Invert timeline wheel" }));
  expect(save).toHaveBeenCalledWith({ invertTimelineWheel: true });
});

function mountDock() {
  vi.stubGlobal("innerWidth", 640);
  vi.stubGlobal("innerHeight", 360);
  const dock = document.createElement("div");
  dock.className = "dock";
  // jsdom has no Web Animations.
  const animations = vi.fn((): Animation[] => []);
  dock.getAnimations = animations;
  const button = dock.appendChild(document.createElement("button"));
  button.className = "sub-btn";
  const measure = vi.fn(() => new DOMRect(540, 300, 36, 36));
  button.getBoundingClientRect = measure;
  document.body.append(dock);
  const panel = render(SubtitlePopover).getByRole("dialog");
  Object.defineProperty(panel, "offsetWidth", { value: 330 });
  return { dock, animations, measure, panel };
}

// Mutation observers report in a microtask.
const settle = () => new Promise((resolve) => setTimeout(resolve));

it("tracks dock movement, clamps at the edge and flips at the top", async () => {
  const { dock, measure, panel } = mountDock();
  await fireEvent(window, new Event("resize"));
  expect(panel.style.left).toBe("300px");
  expect(panel.style.bottom).toBe("70px");
  expect(panel.style.maxHeight).toBe("280px");
  measure.mockReturnValue(new DOMRect(220, 40, 36, 36));
  dock.classList.add("top");
  await settle();
  expect(panel.style.left).toBe("73px");
  expect(panel.style.top).toBe("86px");
  expect(panel.style.maxHeight).toBe("264px");
  const writes = new MutationObserver(() => {});
  writes.observe(panel, { attributes: true, attributeFilter: ["style"] });
  await fireEvent(window, new Event("resize"));
  expect(writes.takeRecords()).toHaveLength(0);
  writes.disconnect();
  dock.remove();
  await settle();
  expect(panel.style.cssText).toBe("");
  document.body.append(dock);
  await settle();
  expect(panel.style.left).toBe("73px");
  measure.mockReturnValue(new DOMRect(200, 40, 36, 36));
  dock.style.setProperty("--dock-scale", "0.9");
  await settle();
  expect(panel.style.left).toBe("53px");
});

it("measures every frame while the dock animates and not at all when nothing changed", async () => {
  const frames: FrameRequestCallback[] = [];
  vi.stubGlobal("requestAnimationFrame", (fn: FrameRequestCallback) => frames.push(fn));
  const { dock, animations, measure, panel } = mountDock();
  await settle();
  frames.length = 0;
  measure.mockClear();

  animations.mockReturnValue([{} as Animation]);
  dock.classList.add("top");
  await settle();
  expect(measure).toHaveBeenCalledTimes(1);
  expect(frames).toHaveLength(1);
  measure.mockReturnValue(new DOMRect(220, 40, 36, 36));
  frames[0](0);
  expect(panel.style.left).toBe("73px");
  expect(frames).toHaveLength(2);
  animations.mockReturnValue([]);
  measure.mockReturnValue(new DOMRect(200, 40, 36, 36));
  frames[1](1);
  // The frame that finds the animation finished still takes the final position.
  expect(panel.style.left).toBe("53px");
  expect(frames).toHaveLength(2);

  const fill = dock.appendChild(document.createElement("div"));
  await settle();
  measure.mockClear();
  // The timeline moves on every playback update; that cannot move the button.
  fill.style.width = "50%";
  await settle();
  expect(measure).not.toHaveBeenCalled();
  expect(frames).toHaveLength(2);
});

it("leaves the position to the stylesheet when there is no dock button", () => {
  const panel = render(SubtitlePopover).getByRole("dialog");
  expect(panel.style.cssText).toBe("");
});
