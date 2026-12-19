/**
 * Timing reset decisions, kept pure so the file-load path stays honest.
 * A remembered sub-delay/sub-speed pair only makes sense for a file on disk:
 * a stream address has no video row, so there is nothing to restore.
 */

/** A stream address (`scheme://...`) is never a file on disk. */
export function isLocalMediaPath(path: string): boolean {
  return path.length > 0 && !path.includes("://");
}
