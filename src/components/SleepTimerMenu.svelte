<script lang="ts">
  import { onMount } from "svelte";
  import { trapFocus } from "../lib/a11y";
  import {
    AFTER_PLAYBACK_LABELS,
    MAX_CUSTOM_MINUTES,
    SLEEP_TIMER_PRESETS,
    cancelTimer,
    formatRemaining,
    idleState,
    parseCustomMinutes,
    pauseTimer,
    remainingMs,
    resumeTimer,
    setAfterPlayback,
    startTimer,
    type AfterPlaybackAction,
    type SleepTimerState,
  } from "../lib/sleepTimer";

  interface Props {
    /** Controlled timer state; omit to manage internally. */
    timer?: SleepTimerState;
    /** Current wall clock in ms (pass Date.now() from the integrator each tick). */
    now?: number;
    onclose?: () => void;
    /** Fired whenever the timer state changes. */
    onchange?: (timer: SleepTimerState) => void;
  }

  let {
    timer = $bindable(idleState()),
    now = Date.now(),
    onclose = () => {},
    onchange = () => {},
  }: Props = $props();

  let custom = $state("");
  let customError = $state("");
  let panel = $state<HTMLDivElement | null>(null);

  // The host owns the deadline: it keeps the clock running after this panel
  // closes, so a timer can fire while the menu is not on screen.

  function commit(next: SleepTimerState) {
    timer = next;
    onchange(next);
  }

  function choosePreset(minutes: number) {
    commit(startTimer(minutes, Date.now(), timer.action));
    customError = "";
  }

  function applyCustom() {
    const minutes = parseCustomMinutes(custom);
    if (minutes === null) {
      customError = `Enter 1–${MAX_CUSTOM_MINUTES} minutes.`;
      return;
    }
    customError = "";
    choosePreset(minutes);
  }

  function togglePause() {
    if (timer.status === "running") commit(pauseTimer(timer, Date.now()));
    else if (timer.status === "paused") commit(resumeTimer(timer, Date.now()));
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      onclose();
    }
  }

  const actions = Object.keys(AFTER_PLAYBACK_LABELS) as AfterPlaybackAction[];

  onMount(() => {
    panel?.querySelector<HTMLElement>("button")?.focus();
  });

  const timeLabel = $derived(formatRemaining(timer, now));
  const percent = $derived(timer.durationMs > 0 ? Math.min(100, (remainingMs(timer, now) / timer.durationMs) * 100) : 0);
</script>

<div class="sleep-scrim" role="presentation" onmousedown={(event) => { if (event.target === event.currentTarget) onclose(); }}>
  <div
    class="sleep-menu"
    role="dialog"
    aria-modal="true"
    aria-label="Sleep timer"
    tabindex="-1"
    bind:this={panel}
    use:trapFocus
    onkeydown={onKeydown}
  >
    <header>
      <h2>Sleep timer</h2>
      <button class="icon-btn" aria-label="Close sleep timer" onclick={onclose}>✕</button>
    </header>

    <div class="sleep-status" role="status" aria-live="polite">
      <strong>{timeLabel}</strong>
      <span>{timer.status === "running" ? "until stop" : timer.status === "paused" ? "paused" : ""}</span>
    </div>
    {#if timer.status !== "idle"}
      <div
        class="sleep-bar"
        role="progressbar"
        aria-label="Sleep timer remaining"
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={Math.round(percent)}
      ><i style={`width:${percent.toFixed(1)}%`}></i></div>
    {/if}

    <section aria-labelledby="sleep-presets">
      <h3 id="sleep-presets">Stop after</h3>
      <div class="preset-grid">
        {#each SLEEP_TIMER_PRESETS as preset (preset.minutes)}
          <button
            class:on={timer.status !== "idle" && Math.abs(timer.durationMs - preset.minutes * 60_000) < 1000}
            aria-pressed={timer.status !== "idle" && Math.abs(timer.durationMs - preset.minutes * 60_000) < 1000}
            onclick={() => choosePreset(preset.minutes)}
          >{preset.label}</button>
        {/each}
      </div>
      <div class="custom-row">
        <label>
          <span>Custom (minutes)</span>
          <input
            class="input"
            type="number"
            min="1"
            max={MAX_CUSTOM_MINUTES}
            step="1"
            bind:value={custom}
            onkeydown={(event) => { if (event.key === "Enter") applyCustom(); }}
            aria-label="Custom sleep timer minutes"
          />
        </label>
        <button class="btn" onclick={applyCustom}>Set</button>
      </div>
      {#if customError}<p class="error" role="alert">{customError}</p>{/if}
    </section>

    <section aria-labelledby="sleep-after">
      <h3 id="sleep-after">Then</h3>
      <div class="action-list">
        {#each actions as action (action)}
          <button
            class:on={timer.action === action}
            role="radio"
            aria-checked={timer.action === action}
            onclick={() => commit(setAfterPlayback(timer, action))}
          >
            <span class="radio-dot" aria-hidden="true"></span>
            {AFTER_PLAYBACK_LABELS[action]}
          </button>
        {/each}
      </div>
    </section>

    <footer>
      {#if timer.status === "running"}
        <button class="btn" onclick={togglePause} aria-label="Pause sleep timer">Pause</button>
        <button class="btn danger" onclick={() => commit(cancelTimer(timer))}>Cancel timer</button>
      {:else if timer.status === "paused"}
        <button class="btn primary" onclick={togglePause} aria-label="Resume sleep timer">Resume</button>
        <button class="btn danger" onclick={() => commit(cancelTimer(timer))}>Cancel timer</button>
      {:else}
        <button class="btn" onclick={onclose}>Done</button>
      {/if}
    </footer>
  </div>
</div>

<style>
  .sleep-scrim {
    position: fixed;
    inset: 0;
    z-index: 55;
    background: rgba(0, 0, 0, 0.4);
    display: grid;
    place-items: center;
    padding: 20px;
  }

  .sleep-menu {
    width: min(400px, 100%);
    max-height: calc(100vh - 40px);
    overflow-y: auto;
    background: var(--panel, #161618);
    color: var(--text, #f4f4f5);
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    border-radius: 16px;
    box-shadow: 0 26px 80px rgba(0, 0, 0, 0.55);
    padding: 18px;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 620;
  }

  .icon-btn {
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: inherit;
  }

  .icon-btn:hover { background: var(--panel-2, #202024); }

  .sleep-status {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 16px 0 8px;
  }

  .sleep-status strong {
    font-size: 34px;
    font-weight: 650;
    letter-spacing: -0.03em;
    font-variant-numeric: tabular-nums;
  }

  .sleep-status span {
    color: var(--muted, #a7a7b0);
    font-size: 12px;
  }

  .sleep-bar {
    height: 5px;
    border-radius: 999px;
    background: var(--panel-2, #202024);
    overflow: hidden;
  }

  .sleep-bar i {
    display: block;
    height: 100%;
    background: var(--accent, #f5b45c);
  }

  section {
    margin-top: 18px;
  }

  h3 {
    margin: 0 0 8px;
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.09em;
    text-transform: uppercase;
    color: var(--muted, #a7a7b0);
  }

  .preset-grid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }

  .preset-grid button,
  .btn {
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    background: var(--panel-2, #202024);
    color: inherit;
    border-radius: 9px;
    padding: 8px 10px;
    font-size: 12.5px;
  }

  .preset-grid button.on,
  .btn.primary {
    background: var(--accent, #f5b45c);
    border-color: transparent;
    color: var(--on-accent, #111111);
    font-weight: 600;
  }

  .btn.danger { color: var(--danger, #ff8a8a); }

  .custom-row {
    display: flex;
    align-items: flex-end;
    gap: 8px;
    margin-top: 10px;
  }

  .custom-row label {
    flex: 1;
    display: grid;
    gap: 4px;
    color: var(--muted, #a7a7b0);
    font-size: 12px;
  }

  .input {
    width: 100%;
    border: 1px solid var(--line, rgba(255, 255, 255, 0.14));
    background: var(--panel-2, #202024);
    color: inherit;
    border-radius: 9px;
    padding: 8px 10px;
    font-size: 13px;
  }

  .input:focus-visible {
    outline: 2px solid var(--accent, #f5b45c);
    outline-offset: 2px;
  }

  .error {
    color: var(--danger, #ff8a8a);
    font-size: 12px;
    margin: 6px 0 0;
  }

  .action-list {
    display: grid;
    gap: 4px;
  }

  .action-list button {
    display: flex;
    align-items: center;
    gap: 9px;
    border: 1px solid transparent;
    background: transparent;
    color: inherit;
    border-radius: 8px;
    padding: 7px 9px;
    text-align: left;
    font-size: 13px;
  }

  .action-list button.on {
    border-color: var(--accent, #f5b45c);
    background: var(--accent-soft, rgba(245, 180, 92, 0.16));
  }

  .radio-dot {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    border: 2px solid var(--muted, #a7a7b0);
    flex: none;
  }

  .action-list button.on .radio-dot {
    border-color: var(--accent, #f5b45c);
    background: var(--accent, #f5b45c);
  }

  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 20px;
    padding-top: 14px;
    border-top: 1px solid var(--line, rgba(255, 255, 255, 0.14));
  }
</style>

