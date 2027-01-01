export interface WheelGeometry {
  pointerX: number;
  width: number;
  overTimeline: boolean;
  hasMedia: boolean;
}

export type WheelTarget = "seek" | "volume" | "none";

export function wheelTarget({ pointerX, width, overTimeline, hasMedia }: WheelGeometry): WheelTarget {
  if (!hasMedia) return "none";
  if (overTimeline) return "seek";
  if (width > 0 && pointerX > width / 2) return "volume";
  return "seek";
}

/** Wheel up (negative delta) moves forward or louder. */
export function wheelStep(deltaY: number, inverted = false): number {
  if (deltaY === 0) return 0;
  return (deltaY < 0) !== inverted ? 1 : -1;
}

export type TapZone = "back" | "play" | "forward";

export function tapZone(pointerX: number, width: number): TapZone {
  if (width <= 0) return "play";
  const third = width / 3;
  if (pointerX < third) return "back";
  if (pointerX > third * 2) return "forward";
  return "play";
}

export function isDoubleTap(lastTapAt: number, now: number, threshold = 320): boolean {
  return lastTapAt > 0 && now - lastTapAt <= threshold;
}
