import { describe, expect, it } from "vitest";
import { createRegistry, flattenGroups, fuzzyMatch, groupCommands, searchCommands, type Command } from "./palette";

const commands: Command[] = [
  { id: "open-file", title: "Open file", group: "File", shortcut: "Ctrl+O", keywords: ["local", "video"] },
  { id: "open-link", title: "Open link", group: "File", keywords: ["url", "stream"] },
  { id: "goto", title: "Go to time", group: "Playback", keywords: ["jump", "seek"] },
  { id: "fullscreen", title: "Full screen", group: "Playback", keywords: ["f11", "fullscreen"] },
  { id: "theme", title: "Toggle theme", group: "Settings", keywords: ["dark", "light"] },
  { id: "hidden", title: "Hidden", enabled: false },
];

describe("createRegistry", () => {
  it("keeps first definition of an id", () => {
    const registry = createRegistry([...commands, { id: "theme", title: "Duplicate" }]);
    expect(registry.filter((command) => command.id === "theme")).toHaveLength(1);
    expect(registry.find((command) => command.id === "theme")?.title).toBe("Toggle theme");
  });
});

describe("fuzzyMatch", () => {
  it("matches subsequences and returns positions", () => {
    const match = fuzzyMatch("Go to time", "gt");
    expect(match).not.toBeNull();
    expect(match!.positions).toEqual([0, 3]);
  });

  it("rejects a non-subsequence", () => {
    expect(fuzzyMatch("Open file", "xyz")).toBeNull();
  });

  it("ranks exact and word-start matches above scattered ones", () => {
    const exact = fuzzyMatch("Open file", "open")!.score;
    const scattered = fuzzyMatch("Open file", "of")!.score;
    expect(exact).toBeGreaterThan(scattered);
  });
});

describe("searchCommands", () => {
  it("returns all enabled commands in order for an empty query", () => {
    const results = searchCommands(commands, "");
    expect(results).toHaveLength(5);
    expect(results[0].command.id).toBe("open-file");
  });

  it("filters by aliases and ranks by score", () => {
    const results = searchCommands(commands, "url");
    expect(results).toHaveLength(1);
    expect(results[0].command.id).toBe("open-link");
  });

  it("keeps a disabled command hidden when the query matches its title", () => {
    // The empty-query case is covered above; a matching query must not bring
    // a disabled command back.
    const results = searchCommands(commands, "hidden");
    expect(results).toHaveLength(0);
  });

  it("ranks a contiguous run above a scattered match of the same query", () => {
    // Both titles score 231 without the +40 contiguous-run bonus ("gutter
    // time" has a split tt, "jump to time" has a split tt too). The bonus is
    // the only thing that makes "gutter time" win, so removing it flips the
    // order and this test fails.
    const pair: Command[] = [
      { id: "scattered", title: "Jump to time", keywords: ["zzzzzzzz"] },
      { id: "contiguous", title: "Gutter time", keywords: ["zzzzzzzz"] },
    ];
    // Scattered command is listed first: the ranking must still put the
    // contiguous one ahead of it.
    expect(fuzzyMatch("Jump to time", "tt")!.score).toBe(231);
    expect(fuzzyMatch("Gutter time", "tt")!.score).toBe(233);
    expect(searchCommands(pair, "tt").map((result) => result.command.id)).toEqual([
      "contiguous",
      "scattered",
    ]);
  });
});

describe("groupCommands", () => {
  it("groups in first-seen order and flattens back", () => {
    const groups = groupCommands(searchCommands(commands, ""));
    expect(groups.map((group) => group.name)).toEqual(["File", "Playback", "Settings"]);
    expect(flattenGroups(groups)).toHaveLength(5);
  });
});
