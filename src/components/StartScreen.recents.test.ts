import { describe, expect, it, vi } from "vitest";
import { render } from "@testing-library/svelte";
import StartScreen from "./StartScreen.svelte";

// P6.1/P6.2/P6.3: the home page follows one boolean — are there recents? — and
// the Settings button is always there.

const item = { id: "file-1", title: "Episode one", progress: 0.4 };

function names(container: HTMLElement): string[] {
  return Array.from(container.querySelectorAll(".nav-actions button")).map(
    (button) => (button.textContent ?? "").trim(),
  );
}

describe("StartScreen recents", () => {
  it("offers Start watching, the card and no duplicated buttons when empty", () => {
    const { container } = render(StartScreen, { props: { items: [], onsettings: vi.fn() } });
    expect(container.querySelector("h1")?.textContent).toBe("Start watching");
    expect(container.querySelector(".start-empty")).not.toBeNull();
    const top = names(container);
    for (const gone of ["Open file", "Folders", "Library", "Open link"]) {
      expect(top).not.toContain(gone);
    }
    for (const kept of ["YouTube", "Shortcuts", "Settings"]) {
      expect(top).toContain(kept);
    }
    expect(container.textContent).toContain("Pick up where you left off. Or open something new.");
  });

  it("offers Continue watching and the four buttons when recents exist", () => {
    const { container } = render(StartScreen, { props: { items: [item] } });
    expect(container.querySelector("h1")?.textContent).toBe("Continue watching");
    expect(container.querySelector(".start-empty")).toBeNull();
    const top = names(container);
    for (const kept of ["Open file", "Folders", "Library", "Open link", "YouTube", "Shortcuts", "Settings"]) {
      expect(top).toContain(kept);
    }
    expect(container.textContent).toContain("Pick up where you left off. Or open something new.");
  });

  it("keeps the Settings button in both states and calls it", async () => {
    for (const items of [[], [item]]) {
      const onsettings = vi.fn();
      const { container, unmount } = render(StartScreen, { props: { items, onsettings } });
      const settings = Array.from(container.querySelectorAll<HTMLButtonElement>(".nav-actions button")).find(
        (button) => (button.textContent ?? "").trim() === "Settings",
      );
      expect(settings).toBeDefined();
      settings!.click();
      expect(onsettings).toHaveBeenCalledTimes(1);
      unmount();
    }
  });
});

describe("StartScreen wheel", () => {
  it("turns a vertical wheel into a horizontal scroll on the row only", () => {
    const { container } = render(StartScreen, { props: { items: [item] } });
    const row = container.querySelector<HTMLElement>(".tile-row")!;
    // jsdom has no layout: give the row something to scroll and watch scrollBy.
    Object.defineProperty(row, "scrollWidth", { value: 900, configurable: true });
    Object.defineProperty(row, "clientWidth", { value: 300, configurable: true });
    const scrolled: { left?: number } = {};
    row.scrollBy = ((options: ScrollToOptions) => {
      scrolled.left = options.left;
    }) as typeof row.scrollBy;
    const event = new WheelEvent("wheel", { deltaY: 120, deltaX: 0, bubbles: true, cancelable: true });
    row.dispatchEvent(event);
    expect(scrolled.left).toBe(120);
    expect(event.defaultPrevented).toBe(true);
  });

  it("leaves a touchpad's own horizontal gesture alone", () => {
    const { container } = render(StartScreen, { props: { items: [item] } });
    const row = container.querySelector<HTMLElement>(".tile-row")!;
    const scrolled = vi.fn();
    row.scrollBy = scrolled as unknown as typeof row.scrollBy;
    const event = new WheelEvent("wheel", { deltaY: 30, deltaX: 120, bubbles: true, cancelable: true });
    row.dispatchEvent(event);
    expect(scrolled).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
  });

  it("does not swallow a wheel when the row has nothing to scroll", () => {
    const { container } = render(StartScreen, { props: { items: [item] } });
    const row = container.querySelector<HTMLElement>(".tile-row")!;
    Object.defineProperty(row, "scrollWidth", { value: 300, configurable: true });
    Object.defineProperty(row, "clientWidth", { value: 300, configurable: true });
    row.scrollBy = (() => undefined) as typeof row.scrollBy;
    const event = new WheelEvent("wheel", { deltaY: 120, deltaX: 0, bubbles: true, cancelable: true });
    row.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
  });
});
