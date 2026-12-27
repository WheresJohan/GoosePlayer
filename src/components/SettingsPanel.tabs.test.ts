import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import SettingsPanel from "./SettingsPanel.svelte";

vi.mock("../lib/api", () => ({
  api: {
    tmdbStatus: async () => ({ keySet: false }),
    ytToolsStatus: async () => null,
    linkTypeStatus: async () => false,
    osStatus: async () => null,
  },
}));

const GROUPS: Record<string, string[]> = {
  Playback: ["Files", "Playback", "Recent videos"],
  Picture: ["Picture", "Screenshots", "Media info"],
  "Audio & subtitles": ["Audio", "Subtitles", "Languages"],
  Interface: ["Appearance", "Layout", "Window", "Keyboard"],
  Online: ["Links and YouTube", "OpenSubtitles", "TMDB"],
  About: ["About"],
};

function setup() {
  const view = render(SettingsPanel);
  const tabs = view.getAllByRole("tab");
  const open = () => {
    const selected = tabs.filter((tab) => tab.getAttribute("aria-selected") === "true");
    const active = [...view.container.querySelectorAll(".tab-panel.active")];
    expect(selected).toHaveLength(1);
    expect(active.map((panel) => panel.id)).toEqual([selected[0].getAttribute("aria-controls")]);
    expect(tabs.filter((tab) => tab.tabIndex === 0)).toEqual(selected);
    return selected[0].textContent;
  };
  return { view, tabs, open };
}

describe("Settings tabs", () => {
  afterEach(cleanup);

  it("puts every section under one named tab and opens the first", () => {
    const { view, tabs, open } = setup();
    expect(tabs.map((tab) => tab.textContent)).toEqual(Object.keys(GROUPS));
    for (const tab of tabs) {
      const panel = view.container.querySelector(`#${tab.getAttribute("aria-controls")}`)!;
      expect(panel.getAttribute("aria-labelledby")).toBe(tab.id);
      expect([...panel.querySelectorAll("h3")].map((heading) => heading.textContent)).toEqual(GROUPS[tab.textContent!]);
    }
    expect(open()).toBe("Playback");
  });

  it("keeps an unsaved entry when the tab changes and changes back", async () => {
    const { view, tabs, open } = setup();
    await fireEvent.click(tabs[4]);
    const key = view.getByLabelText("TMDB API Read Access Token") as HTMLInputElement;
    await fireEvent.input(key, { target: { value: "draft" } });
    await fireEvent.click(tabs[0]);
    expect(open()).toBe("Playback");
    await fireEvent.click(tabs[4]);
    expect(open()).toBe("Online");
    expect((view.getByLabelText("TMDB API Read Access Token") as HTMLInputElement).value).toBe("draft");
  });

  it("moves with the arrows, Home and End without reaching the player's shortcuts", async () => {
    const { tabs, open } = setup();
    const shortcut = vi.fn();
    window.addEventListener("keydown", shortcut);
    tabs[0].focus();
    for (const [key, name] of [["ArrowLeft", "About"], ["ArrowRight", "Playback"], ["ArrowRight", "Picture"], ["End", "About"], ["Home", "Playback"]]) {
      await fireEvent.keyDown(document.activeElement!, { key });
      expect(open()).toBe(name);
      expect(document.activeElement?.textContent).toBe(name);
    }
    expect(shortcut).not.toHaveBeenCalled();
    await fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await fireEvent.keyDown(document.activeElement!, { key: "ArrowRight", ctrlKey: true });
    expect(shortcut).toHaveBeenCalledTimes(2);
    expect(open()).toBe("Playback");
    window.removeEventListener("keydown", shortcut);
  });
});
