import { expect, it } from "vitest";
import { render } from "@testing-library/svelte";
import type { Track } from "../lib/types";
import QuickSettingsDrawer from "./QuickSettingsDrawer.svelte";

it("shows the subtitle track that is on", () => {
  const track = { id: 2, type: "sub", title: "English", lang: "eng", selected: true } as Track;
  const { getByLabelText, rerender } = render(QuickSettingsDrawer, {
    props: { subtitleTracks: [track], selectedSubtitleId: 2 as number | string },
  });
  const select = getByLabelText("Subtitle track", { selector: "select" }) as HTMLSelectElement;
  expect(select.selectedOptions[0]?.textContent).toContain("English");
  return rerender({ selectedSubtitleId: "no" }).then(() => {
    expect(select.selectedOptions[0]?.textContent).toBe("Off");
  });
});

it("says at the button what Anime4K is for and what it does to HDR films", () => {
  const { container } = render(QuickSettingsDrawer, { props: { open: true } });
  const buttons = [...container.querySelectorAll("[aria-label=Upscaling] button")];
  expect(buttons.map((button) => [button.textContent, button.getAttribute("title")])).toEqual([
    ["Off", null],
    ["Sharpen", null],
    ["FSR", null],
    ["Anime4K", "For cartoons. It can make HDR films darker."],
  ]);
});
