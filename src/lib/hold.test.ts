import { describe, expect, it } from "vitest";
import { HoldState } from "./hold";

describe("hold state", () => {
  it("starts one hold and ignores a second source", () => {
    const hold = new HoldState();
    expect(hold.begin("key")).toBe(true);
    expect(hold.begin("mouse")).toBe(false);
    expect(hold.active).toBe("key");
  });

  it("a mouse release does not end a key hold", () => {
    const hold = new HoldState();
    hold.begin("key");
    expect(hold.release("mouse")).toBe(false);
    expect(hold.active).toBe("key");
    expect(hold.release("key")).toBe(true);
    expect(hold.active).toBeNull();
  });

  it("a key release does not end a mouse hold", () => {
    const hold = new HoldState();
    hold.begin("mouse");
    expect(hold.release("key")).toBe(false);
    expect(hold.active).toBe("mouse");
  });

  it("a focus loss or pointercancel ends either hold", () => {
    const key = new HoldState();
    key.begin("key");
    expect(key.end()).toBe(true);
    expect(key.active).toBeNull();

    const mouse = new HoldState();
    mouse.begin("mouse");
    expect(mouse.end()).toBe(true);
    expect(mouse.active).toBeNull();
  });

  it("ending when nothing is held does nothing", () => {
    expect(new HoldState().end()).toBe(false);
  });
});
