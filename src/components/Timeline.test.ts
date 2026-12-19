import { describe, expect, it } from "vitest";
import { render } from "@testing-library/svelte";
import Timeline from "./Timeline.svelte";

describe("Timeline", () => {
  it("draws the track, the progress fill, chapter ticks and A-B marks", () => {
    const { container } = render(Timeline, {
      props: {
        position: 30,
        duration: 120,
        chapters: [{ time: 60, title: "Part two" }],
        abA: 10,
        abB: 20,
        onseek: () => undefined,
      },
    });

    expect(container.querySelector(".track")).not.toBeNull();
    const fill = container.querySelector<HTMLElement>(".fill");
    expect(fill?.style.width).toBe("25%");
    expect(container.querySelectorAll(".chapter-tick").length).toBe(1);
    expect(container.querySelectorAll(".ab-mark").length).toBe(2);
    expect(container.querySelector('[role="slider"]')?.getAttribute("aria-valuenow")).toBe("30");
  });
});
