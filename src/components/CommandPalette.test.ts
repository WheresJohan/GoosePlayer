import { describe, expect, it } from "vitest";
import { fireEvent, render } from "@testing-library/svelte";
import CommandPalette from "./CommandPalette.svelte";

describe("CommandPalette choice", () => {
  it("closes before the command runs, so a window the command opens stays", async () => {
    const calls: string[] = [];
    const { getByText } = render(CommandPalette, {
      props: {
        commands: [{ id: "app-library", title: "Library", group: "App" }],
        oncommand: (id: string) => calls.push(id),
        onclose: () => calls.push("close"),
      },
    });
    await fireEvent.click(getByText("Library"));
    expect(calls).toEqual(["close", "app-library"]);
  });
});

describe("CommandPalette outside text", () => {
  it("shows a hostile title as text and creates no element from it", () => {
    const hostile = '<img src=x onerror="alert(1)"> & <b>bold</b>';
    const { container } = render(CommandPalette, {
      props: {
        open: true,
        commands: [{ id: "outside", title: hostile, group: "Outside" }],
      },
    });

    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector(".palette-row-title b")).toBeNull();
    expect(container.textContent).toContain(hostile);
  });
});
