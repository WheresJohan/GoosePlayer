export interface CropRect {
  width: number;
  height: number;
  x: number;
  y: number;
}

export function cropRect(
  width: number | null,
  height: number | null,
  x: number | null,
  y: number | null,
): CropRect | null {
  if (width === null || height === null || x === null || y === null) return null;
  if (width <= 0 || height <= 0) return null;
  return { width, height, x, y };
}

/**
 * The LGPL crop detector. `format=yuv420p` first: bbox compares `min_val`
 * with the video's own sample values, and on 10-bit video black is 64, so a
 * plain `bbox=min_val=24` counts the bars as picture.
 */
export const BBOX_FILTER = "@gpcrop:lavfi=[format=yuv420p,bbox=min_val=24]";

export interface BboxSample {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * The outer edge of several `bbox` samples: a dark scene can shrink the box on
 * one frame, so the widest box of the samples is the picture. Coordinates and
 * sizes are made even, and the rectangle stays inside the outer box.
 */
export function bboxRect(samples: BboxSample[]): CropRect | null {
  let x1 = Number.POSITIVE_INFINITY;
  let y1 = Number.POSITIVE_INFINITY;
  let x2 = Number.NEGATIVE_INFINITY;
  let y2 = Number.NEGATIVE_INFINITY;
  for (const sample of samples) {
    if (sample.w <= 0 || sample.h <= 0) continue;
    x1 = Math.min(x1, sample.x);
    y1 = Math.min(y1, sample.y);
    x2 = Math.max(x2, sample.x + sample.w - 1);
    y2 = Math.max(y2, sample.y + sample.h - 1);
  }
  if (!Number.isFinite(x1) || !Number.isFinite(y1)) return null;
  const x = Math.max(0, Math.floor(x1 / 2) * 2);
  const y = Math.max(0, Math.floor(y1 / 2) * 2);
  const width = Math.floor((x2 - x + 1) / 2) * 2;
  const height = Math.floor((y2 - y + 1) / 2) * 2;
  if (width <= 0 || height <= 0) return null;
  return { width, height, x, y };
}

export function cropToVideoCrop(rect: CropRect): string {
  return `${rect.width}x${rect.height}+${rect.x}+${rect.y}`;
}

/**
 * An absolute crop belongs to the file it was found on. A named aspect preset
 * is not a stored rectangle and is recomputed for the next file, so it stays.
 */
export function cropForNewFile(crop: string): string {
  return /^\d+x\d+/.test(crop) ? "none" : crop;
}

export function isUsefulCrop(rect: CropRect, videoWidth: number, videoHeight: number): boolean {
  if (videoWidth <= 0 || videoHeight <= 0) return false;
  if (rect.width > videoWidth || rect.height > videoHeight) return false;
  return videoWidth - rect.width >= 4 || videoHeight - rect.height >= 4;
}

const ASPECTS: Record<string, number> = {
  "16:9": 16 / 9,
  "4:3": 4 / 3,
  "1:1": 1,
  "21:9": 21 / 9,
  "2.39:1": 2.39,
};

/** mpv reports a width/height ratio; map it back to the preset name. */
export function aspectName(value: string): string {
  if (!value || value === "no") return "auto";
  const ratio = Number.parseFloat(value);
  for (const [name, target] of Object.entries(ASPECTS)) {
    if (Number.isFinite(ratio) && Math.abs(ratio - target) < 0.001) return name;
  }
  return value;
}

/** Centre-crop a source frame to one of the presets. */
export function aspectCrop(preset: string, width: number, height: number): CropRect | null {
  if (width <= 0 || height <= 0) return null;
  const target = ASPECTS[preset];
  if (!target) return null;
  const source = width / height;
  if (Math.abs(source - target) < 0.001) return { width, height, x: 0, y: 0 };
  if (source > target) {
    const cropWidth = Math.round(height * target);
    return {
      width: cropWidth,
      height,
      x: Math.round((width - cropWidth) / 2),
      y: 0,
    };
  }
  const cropHeight = Math.round(width / target);
  return {
    width,
    height: cropHeight,
    x: 0,
    y: Math.round((height - cropHeight) / 2),
  };
}
