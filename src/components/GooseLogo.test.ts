import { render } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import SettingsPanel from "./SettingsPanel.svelte";
import StartScreen from "./StartScreen.svelte";

vi.mock("../lib/api", () => ({
  api: {
    tmdbStatus: async () => ({ keySet: false }),
    ytToolsStatus: async () => null,
    linkTypeStatus: async () => false,
    osStatus: async () => null,
  },
}));

const logo = new URL("../lib/assets/gooseplayer-icon.svg", import.meta.url).href;

describe("GoosePlayer logo", () => {
  it("decorates the start screen name without adding a drag target or accessible label", () => {
    const view = render(StartScreen);
    const name = view.getByText("GoosePlayer");
    const mark = name.previousElementSibling as HTMLImageElement;
    expect(mark).toBeInstanceOf(HTMLImageElement);
    expect(mark.src).toBe(logo);
    expect(mark.alt).toBe("");
    expect(mark.getAttribute("aria-hidden")).toBe("true");
    expect(mark.draggable).toBe(false);
    view.unmount();
  });

  it("shows the same logo beside the app name and version in Settings > About", () => {
    const view = render(SettingsPanel);
    const mark = view.getByRole("img", { name: "GoosePlayer icon" }) as HTMLImageElement;
    expect(mark.src).toBe(logo);
    const about = mark.closest("#settings-about");
    expect(about?.querySelector(".about-line")?.textContent).toContain("GoosePlayer");
    expect(mark.nextElementSibling?.querySelector(".about-version")).toBeTruthy();
    view.unmount();
  });
});
