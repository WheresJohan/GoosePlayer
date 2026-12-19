import { describe, expect, it } from "vitest";
import {
  cancelTimer,
  fireTimer,
  formatRemaining,
  idleState,
  isExpired,
  parseCustomMinutes,
  pauseTimer,
  remainingMs,
  resumeTimer,
  setAfterPlayback,
  startTimer,
} from "./sleepTimer";

describe("startTimer / remainingMs", () => {
  it("counts down from the requested duration", () => {
    const state = startTimer(5, 1_000_000, "pause");
    expect(remainingMs(state, 1_000_000)).toBe(300_000);
    expect(remainingMs(state, 1_030_000)).toBe(270_000);
    expect(state.action).toBe("pause");
  });

  it("clamps to zero and reports expiry", () => {
    const state = startTimer(5, 0);
    expect(remainingMs(state, 400_000)).toBe(0);
    expect(isExpired(state, 400_000)).toBe(true);
    expect(isExpired(state, 100_000)).toBe(false);
  });
});

describe("pause / resume", () => {
  it("freezes and resumes from the remainder", () => {
    const running = startTimer(15, 0);
    const paused = pauseTimer(running, 60_000);
    expect(paused.status).toBe("paused");
    expect(remainingMs(paused, 999_999)).toBe(840_000);
    const resumed = resumeTimer(paused, 1_000_000);
    expect(remainingMs(resumed, 1_030_000)).toBe(810_000);
  });

  it("is idempotent on wrong states", () => {
    const idle = idleState();
    expect(pauseTimer(idle, 0)).toBe(idle);
    expect(resumeTimer(idle, 0)).toBe(idle);
  });
});

describe("fire / cancel / action", () => {
  it("fires a running timer and cancels back to idle", () => {
    const running = startTimer(30, 0, "close");
    const fired = fireTimer(running);
    expect(fired.status).toBe("fired");
    expect(remainingMs(fired, 0)).toBe(0);
    const cancelled = cancelTimer(fired);
    expect(cancelled.status).toBe("idle");
    expect(cancelled.action).toBe("close");
  });

  it("changes the after-playback action without stopping the timer", () => {
    const running = startTimer(5, 0);
    const changed = setAfterPlayback(running, "shutdown");
    expect(changed.action).toBe("shutdown");
    expect(changed.endsAt).toBe(running.endsAt);
  });
});

describe("parseCustomMinutes", () => {
  it("accepts positive numbers only", () => {
    expect(parseCustomMinutes("7")).toBe(7);
    expect(parseCustomMinutes(" 12.5 ")).toBe(12.5);
    expect(parseCustomMinutes("0")).toBeNull();
    expect(parseCustomMinutes("-5")).toBeNull();
    expect(parseCustomMinutes("abc")).toBeNull();
    expect(parseCustomMinutes("601")).toBeNull();
  });
});

describe("formatRemaining", () => {
  it("formats clock labels", () => {
    expect(formatRemaining(idleState(), 0)).toBe("Off");
    expect(formatRemaining(startTimer(5, 0), 0)).toBe("5:00");
    expect(formatRemaining(startTimer(5, 0), 1_000)).toBe("4:59");
    expect(formatRemaining(startTimer(1, 0), 59_000)).toBe("0:01");
  });
});
