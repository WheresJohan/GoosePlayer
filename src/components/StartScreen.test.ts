import { describe, expect, it, vi } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import StartScreen from "./StartScreen.svelte";

describe("StartScreen drag regions", () => {
  const item = { id: "file-1", title: "Episode one", progress: 0.4 };

  function renderStart(onresume = vi.fn()) {
    const view = render(StartScreen, { props: { items: [item], onresume } });
    return { ...view, onresume };
  }

  it("marks background containers as drag regions but not buttons", () => {
    const { container } = renderStart();

    expect(container.querySelector(".start")?.hasAttribute("data-tauri-drag-region")).toBe(true);
    expect(container.querySelector(".start-nav")?.hasAttribute("data-tauri-drag-region")).toBe(true);
    expect(container.querySelector(".start-hero")?.hasAttribute("data-tauri-drag-region")).toBe(true);
    expect(container.querySelector(".start-main")?.hasAttribute("data-tauri-drag-region")).toBe(true);

    const tile = container.querySelector<HTMLButtonElement>(".tile");
    expect(tile).not.toBeNull();
    expect(tile?.hasAttribute("data-tauri-drag-region")).toBe(false);
    for (const button of container.querySelectorAll("button")) {
      expect(button.hasAttribute("data-tauri-drag-region")).toBe(false);
    }
  });

  it("still resumes a tile when clicked under a drag region", async () => {
    const { container, onresume } = renderStart();
    const tile = container.querySelector<HTMLButtonElement>(".tile");
    expect(tile).not.toBeNull();

    await fireEvent.click(tile!);

    expect(onresume).toHaveBeenCalledTimes(1);
    expect(onresume).toHaveBeenCalledWith(item.id);
  });
});

describe("StartScreen window controls", () => {
  it("renders the three buttons only when their handlers are passed", async () => {
    const onminimize = vi.fn();
    const onmaximize = vi.fn();
    const onclose = vi.fn();
    const view = render(StartScreen, { props: { onminimize, onmaximize, onclose } });

    const buttons = [...view.container.querySelectorAll<HTMLButtonElement>(".window-actions button")];
    expect(buttons.map((b) => b.getAttribute("aria-label"))).toEqual([
      "Minimize window",
      "Maximize window",
      "Close window",
    ]);

    for (const button of buttons) await fireEvent.click(button);
    expect(onminimize).toHaveBeenCalledTimes(1);
    expect(onmaximize).toHaveBeenCalledTimes(1);
    expect(onclose).toHaveBeenCalledTimes(1);

    const bare = render(StartScreen);
    expect(bare.container.querySelector(".window-actions")).toBeNull();
  });
});
