/**
 * H5 — Sleep timer and after-playback actions.
 * Pure time math: the integrating component owns the wall clock and passes
 * `now` (ms) in, so tests are deterministic and timers never live in this file.
 */

export type AfterPlaybackAction = "nothing" | "pause" | "close" | "shutdown";

export const AFTER_PLAYBACK_LABELS: Record<AfterPlaybackAction, string> = {
  nothing: "Do nothing",
  pause: "Pause playback",
  close: "Close the player",
  shutdown: "Shut down the PC (ask first)",
};

export type TimerStatus = "idle" | "running" | "paused" | "fired";

export interface SleepTimerState {
  status: TimerStatus;
  /** Wall-clock deadline in ms; null when not running. */
  endsAt: number | null;
  /** Milliseconds left when paused. */
  remainingMs: number;
  /** Total duration originally requested, for progress display. */
  durationMs: number;
  action: AfterPlaybackAction;
}

export interface SleepTimerPreset {
  label: string;
  minutes: number;
}

export const SLEEP_TIMER_PRESETS: SleepTimerPreset[] = [
  { label: "5 min", minutes: 5 },
  { label: "15 min", minutes: 15 },
  { label: "30 min", minutes: 30 },
  { label: "60 min", minutes: 60 },
];

export const MAX_CUSTOM_MINUTES = 600;

export function idleState(action: AfterPlaybackAction = "pause"): SleepTimerState {
  return { status: "idle", endsAt: null, remainingMs: 0, durationMs: 0, action };
}

/** Parse a custom minute value from a string or a bound number input. */
export function parseCustomMinutes(input: string | number): number | null {
  if (typeof input === "number") {
    return Number.isFinite(input) && input > 0 && input <= MAX_CUSTOM_MINUTES ? input : null;
  }
  const text = input.trim();
  if (!/^\d+(\.\d+)?$/.test(text)) return null;
  const minutes = Number(text);
  if (!Number.isFinite(minutes) || minutes <= 0 || minutes > MAX_CUSTOM_MINUTES) return null;
  return minutes;
}

/** Start (or restart) a timer from a number of minutes. */
export function startTimer(minutes: number, now: number, action: AfterPlaybackAction = "pause"): SleepTimerState {
  const safeMinutes = Number.isFinite(minutes) && minutes > 0 ? Math.min(minutes, MAX_CUSTOM_MINUTES) : 5;
  const durationMs = safeMinutes * 60_000;
  return { status: "running", endsAt: now + durationMs, remainingMs: durationMs, durationMs, action };
}

/** Milliseconds until the timer fires; clamped at zero. */
export function remainingMs(state: SleepTimerState, now: number): number {
  if (state.status === "running" && state.endsAt !== null) {
    return Math.max(0, state.endsAt - now);
  }
  if (state.status === "paused") return Math.max(0, state.remainingMs);
  return 0;
}

/** True when a running timer has reached its deadline. */
export function isExpired(state: SleepTimerState, now: number): boolean {
  return state.status === "running" && remainingMs(state, now) <= 0;
}

/** Freeze a running timer at its current remaining time. */
export function pauseTimer(state: SleepTimerState, now: number): SleepTimerState {
  if (state.status !== "running") return state;
  return { ...state, status: "paused", endsAt: null, remainingMs: remainingMs(state, now) };
}

/** Resume a paused timer from the frozen remainder. */
export function resumeTimer(state: SleepTimerState, now: number): SleepTimerState {
  if (state.status !== "paused") return state;
  return { ...state, status: "running", endsAt: now + state.remainingMs };
}

/** Mark a timer as fired (the app then performs the chosen action). */
export function fireTimer(state: SleepTimerState): SleepTimerState {
  if (state.status !== "running") return state;
  return { ...state, status: "fired", endsAt: null, remainingMs: 0 };
}

/** Cancel the timer back to idle, keeping the chosen after-playback action. */
export function cancelTimer(state: SleepTimerState): SleepTimerState {
  return idleState(state.action);
}

/** Change the after-playback action without disturbing the timer. */
export function setAfterPlayback(state: SleepTimerState, action: AfterPlaybackAction): SleepTimerState {
  return { ...state, action };
}

/** Human label for the remaining time, e.g. "14:59" or "<1 min". */
export function formatRemaining(state: SleepTimerState, now: number): string {
  if (state.status === "idle") return "Off";
  if (state.status === "fired") return "Done";
  const ms = remainingMs(state, now);
  if (ms <= 0) return "Done";
  const totalSeconds = Math.ceil(ms / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const pad = (value: number) => String(value).padStart(2, "0");
  return hours > 0 ? `${hours}:${pad(minutes)}:${pad(seconds)}` : `${minutes}:${pad(seconds)}`;
}
