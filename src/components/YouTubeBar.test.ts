import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

import { cleanup, fireEvent, render } from "@testing-library/svelte";
import YouTubeBar from "./YouTubeBar.svelte";
import { player } from "../lib/player.svelte";

describe("YouTubeBar", () => {
  beforeEach(() => {
    cleanup();
    mocks.invoke.mockReset();
    mocks.invoke.mockResolvedValue(null);
    player.youtubeTitle = "";
    player.youtubeUrl = "";
    player.settings.borderless = false;
  });

  it("has one way back, to the player, and no second Home action", () => {
    const { container, getByLabelText, queryByLabelText } = render(YouTubeBar);

    expect(getByLabelText("Back to player (Ctrl+Y)")).not.toBeNull();
    expect(queryByLabelText("Home (start screen)")).toBeNull();
    expect(container.querySelector(".yt-bar")?.hasAttribute("data-tauri-drag-region")).toBe(true);
  });

  it("keeps the page history buttons", () => {
    const { getByLabelText } = render(YouTubeBar);
    expect(getByLabelText("YouTube page back")).not.toBeNull();
    expect(getByLabelText("YouTube page forward")).not.toBeNull();
    expect(getByLabelText("Reload YouTube page")).not.toBeNull();
  });

  it("shows the window controls in borderless mode only", () => {
    const plain = render(YouTubeBar);
    expect(plain.queryByLabelText("Close GoosePlayer")).toBeNull();
    plain.unmount();

    player.settings.borderless = true;
    const { getByLabelText } = render(YouTubeBar);
    expect(getByLabelText("Minimise")).not.toBeNull();
    expect(getByLabelText("Maximise or restore")).not.toBeNull();
    expect(getByLabelText("Close GoosePlayer")).not.toBeNull();
  });

  it("closes the YouTube view from the Player button", async () => {
    player.youtubeOpen = true;
    const { getByLabelText } = render(YouTubeBar);

    await fireEvent.click(getByLabelText("Back to player (Ctrl+Y)"));

    expect(mocks.invoke).toHaveBeenCalledWith("youtube_close");
  });
});
