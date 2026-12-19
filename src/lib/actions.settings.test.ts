import { beforeEach, describe, expect, it, vi } from "vitest";

// P6.3: the chord's action case. The stores are mocked so the case can be
// called without a window, a player or Tauri.
const openPopover = vi.fn();
const openDialog = vi.fn();
const toggleDrawer = vi.fn();

vi.mock("./state.svelte", () => ({
  openPopover: (...args: unknown[]) => openPopover(...args),
  openDialog: (...args: unknown[]) => openDialog(...args),
  toggleDrawer: (...args: unknown[]) => toggleDrawer(...args),
  ui: {},
}));
vi.mock("./player.svelte", () => ({
  player: {
    toggleYoutube: vi.fn(),
    toggleSubtitles: vi.fn(),
    toggleMiniPlayer: vi.fn(),
    toggleFullscreen: vi.fn(),
  },
}));

import { runAction } from "./actions";

describe("settings-full", () => {
  beforeEach(() => {
    openPopover.mockClear();
    openDialog.mockClear();
    toggleDrawer.mockClear();
  });

  it("opens the full Settings page", () => {
    expect(runAction("settings-full", "Ctrl+Q")).toBe(true);
    expect(openPopover).toHaveBeenCalledWith("settings");
  });

  it("leaves plain Q on the quick-settings drawer", () => {
    expect(runAction("quick-settings", "Q")).toBe(true);
    expect(toggleDrawer).toHaveBeenCalledTimes(1);
    expect(openPopover).not.toHaveBeenCalled();
  });
});
