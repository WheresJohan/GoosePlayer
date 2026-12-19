import { afterEach, describe, expect, it, vi } from "vitest";
import { askOwner } from "./confirm";

// The tauri-plugin-dialog confirm returns a Promise; a browser's returns a
// boolean. Only an explicit true is a yes.

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("askOwner", () => {
  it("takes a browser's synchronous boolean", async () => {
    vi.stubGlobal("confirm", () => true);
    await expect(askOwner("Go?")).resolves.toBe(true);
    vi.stubGlobal("confirm", () => false);
    await expect(askOwner("Go?")).resolves.toBe(false);
  });

  it("takes the dialog plugin's Promise", async () => {
    vi.stubGlobal("confirm", async () => true);
    await expect(askOwner("Go?")).resolves.toBe(true);
    vi.stubGlobal("confirm", async () => false);
    await expect(askOwner("Go?")).resolves.toBe(false);
  });

  it("is a no while the box is still open", async () => {
    // The plugin's Promise stays pending until the owner answers.
    vi.stubGlobal("confirm", () => new Promise<boolean>(() => undefined));
    const answer = askOwner("Go?");
    // Give it a turn: a pending box must not read as a yes.
    const raced = await Promise.race([answer, Promise.resolve("pending")]);
    expect(raced).toBe("pending");
  });

  it("treats a failed dialog as a no", async () => {
    vi.stubGlobal("confirm", () => {
      throw new Error("the dialog failed");
    });
    await expect(askOwner("Go?")).resolves.toBe(false);
    vi.stubGlobal("confirm", async () => {
      throw new Error("the dialog failed");
    });
    await expect(askOwner("Go?")).resolves.toBe(false);
  });

  it("does not accept a truthy non-boolean as a yes", async () => {
    vi.stubGlobal("confirm", async () => "Ok");
    await expect(askOwner("Go?")).resolves.toBe(false);
    vi.stubGlobal("confirm", async () => 1);
    await expect(askOwner("Go?")).resolves.toBe(false);
  });
});
