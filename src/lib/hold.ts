export type HoldSource = "key" | "mouse";

/**
 * One "hold for 2x" at a time, whichever started it. A release only ends the
 * hold its own source started; losing the window ends either one.
 */
export class HoldState {
  private source: HoldSource | null = null;

  get active(): HoldSource | null {
    return this.source;
  }

  begin(source: HoldSource): boolean {
    if (this.source !== null) return false;
    this.source = source;
    return true;
  }

  release(source: HoldSource): boolean {
    if (this.source !== source) return false;
    this.source = null;
    return true;
  }

  end(): boolean {
    if (this.source === null) return false;
    this.source = null;
    return true;
  }
}
