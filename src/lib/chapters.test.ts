import { describe, expect, it } from "vitest";
import { chapterKind, kindWord, skipLabel } from "./chapters";

describe("C5.1 chapter names", () => {
  const cases: [string, string | null][] = [
    ["Opening", "intro"],
    ["opening", "intro"],
    ["Opening 1", "intro"],
    ["OP", "intro"],
    [" Op ", "intro"],
    ["op2", "intro"],
    ["Intro", "intro"],
    ["intro 3", "intro"],
    ["Introduction", "intro"],
    ["Recap", "recap"],
    ["RECAP 2", "recap"],
    ["Previously", "recap"],
    ["Previously on", "recap"],
    ["Ending", "credits"],
    ["ED", "credits"],
    ["ed1", "credits"],
    ["Credits", "credits"],
    ["End credits", "credits"],
    ["Outro", "credits"],
    ["Operation", null],
    ["Edward", null],
    ["Introduction to chess", null],
    ["Opening act", null],
    ["The Opening", null],
    ["Precap", null],
    ["Episode", null],
    ["", null],
    ["1", null],
    ["Ending theme by", null],
  ];

  it.each(cases)("%s", (name, expected) => {
    expect(chapterKind(name)).toBe(expected);
  });

  it("has a label for each kind", () => {
    expect(skipLabel("intro")).toBe("Skip intro");
    expect(skipLabel("recap")).toBe("Skip recap");
    expect(skipLabel("credits")).toBe("Skip credits");
    expect(kindWord("intro")).toBe("intro");
    expect(kindWord("recap")).toBe("recap");
    expect(kindWord("credits")).toBe("credits");
  });
});
