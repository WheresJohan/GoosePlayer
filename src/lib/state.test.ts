import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  dismissResumedToasts,
  dismissToast,
  notify,
  notifyResumed,
  RESUME_TOAST_MS,
  ui,
} from "./state.svelte";

describe("notifyResumed", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    ui.toasts = [];
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    ui.toasts = [];
  });

  it("keeps the toast until 2999 ms and removes it by 3001 ms", () => {
    notifyResumed("00:42", () => undefined);

    vi.advanceTimersByTime(RESUME_TOAST_MS - 1);
    expect(ui.toasts.map((toast) => toast.text)).toEqual(["Resumed at 00:42"]);

    vi.advanceTimersByTime(2);
    expect(ui.toasts).toEqual([]);
  });

  it("shows a Start over action that runs the given callback", () => {
    const startOver = vi.fn();
    notifyResumed("1:05", startOver);

    expect(ui.toasts).toHaveLength(1);
    expect(ui.toasts[0].action?.label).toBe("Start over");
    ui.toasts[0].action?.run();
    expect(startOver).toHaveBeenCalledOnce();
  });
});

describe("dismissResumedToasts", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    ui.toasts = [];
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    ui.toasts = [];
  });

  it("removes only resume notices and keeps every other toast", () => {
    notify("Resumed at 00:42", { ms: 60_000 });
    notify("Saved to playlist", { ms: 60_000 });
    notify("Resumed at 1:05", { ms: 60_000 });
    notify("That request is gone.", { tone: "warn", ms: 60_000 });

    dismissResumedToasts();

    expect(ui.toasts.map((toast) => toast.text)).toEqual([
      "Saved to playlist",
      "That request is gone.",
    ]);
  });

  it("clears the resume timers so a dismissed toast cannot come back", () => {
    notify("Resumed at 00:42", { ms: 10 });
    const keptId = notify("Still here", { ms: 1000 });
    dismissResumedToasts();
    vi.advanceTimersByTime(50);

    expect(ui.toasts.map((toast) => toast.id)).toEqual([keptId]);
    dismissToast(keptId);
  });
});
