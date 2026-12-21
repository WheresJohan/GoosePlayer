import { beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/svelte";
import Dock from "./Dock.svelte";

beforeEach(() => cleanup());

describe("Dock transport", () => {
  function renderDock(overrides: Record<string, unknown> = {}) {
    const handlers = {
      onPlay: vi.fn(),
      onPrevFile: vi.fn(),
      onNextFile: vi.fn(),
      onBack: vi.fn(),
      onForward: vi.fn(),
      onSeek: vi.fn(),
      onTime: vi.fn(),
      onVolume: vi.fn(),
      onSubtitles: vi.fn(),
      onSettings: vi.fn(),
      onFullscreen: vi.fn(),
      onHover: vi.fn(),
    };
    const view = render(Dock, {
      props: {
        paused: true,
        position: 30,
        duration: 120,
        volume: 80,
        muted: false,
        chapters: [],
        abA: null,
        abB: null,
        subtitleActive: false,
        hasNext: true,
        visible: true,
        ...handlers,
        ...overrides,
      },
    });
    return { ...view, handlers };
  }

  it("arranges the transport as previous file, back, play, forward, next file", () => {
    const { container } = renderDock();
    const labels = [...container.querySelectorAll<HTMLButtonElement>(".dock > button")].map((button) =>
      button.getAttribute("aria-label"),
    );

    expect(labels.slice(0, 5)).toEqual(["Previous file", "Back 10 seconds", "Play", "Forward 10 seconds", "Next file"]);
    expect(container.querySelector(".play-button")).not.toBeNull();
  });

  it("runs each transport button through its handler", async () => {
    const { getByLabelText, handlers } = renderDock();

    await fireEvent.click(getByLabelText("Previous file"));
    await fireEvent.click(getByLabelText("Back 10 seconds"));
    await fireEvent.click(getByLabelText("Play"));
    await fireEvent.click(getByLabelText("Forward 10 seconds"));
    await fireEvent.click(getByLabelText("Next file"));

    expect(handlers.onPrevFile).toHaveBeenCalledTimes(1);
    expect(handlers.onBack).toHaveBeenCalledTimes(1);
    expect(handlers.onPlay).toHaveBeenCalledTimes(1);
    expect(handlers.onForward).toHaveBeenCalledTimes(1);
    expect(handlers.onNextFile).toHaveBeenCalledTimes(1);
  });

  it("disables the next file button when there is no next file", () => {
    const { getByLabelText } = renderDock({ hasNext: false });
    expect(getByLabelText("Next file")).toHaveProperty("disabled", true);
  });

  it("disables the seek buttons on a live stream", () => {
    const { getByLabelText } = renderDock({ live: true });
    expect(getByLabelText("Back 10 seconds")).toHaveProperty("disabled", true);
    expect(getByLabelText("Forward 10 seconds")).toHaveProperty("disabled", true);
  });
});
