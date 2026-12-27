/// G3: small pure helpers for the folder browser. The page logic lives here so
/// vitest can prove it without a window.

export interface Crumb {
  label: string;
  path: string;
}

/// The path as clickable parts. `C:\Users\example` gives C:\ , Users, example;
/// `\\server\share\Movies` gives `\\server\share`, Movies.
export function crumbs(path: string): Crumb[] {
  const text = path.trim();
  if (!text) return [];
  if (text.startsWith("\\\\")) {
    const parts = text.replace(/\//g, "\\").split("\\").filter(Boolean);
    if (parts.length < 2) return [];
    const root = `\\\\${parts[0]}\\${parts[1]}`;
    const out: Crumb[] = [{ label: root, path: `${root}\\` }];
    let sofar = root;
    for (const part of parts.slice(2)) {
      sofar = `${sofar}\\${part}`;
      out.push({ label: part, path: sofar });
    }
    return out;
  }
  const drive = /^([A-Za-z]:)([\\/]|$)/.exec(text);
  if (!drive) return [];
  const out: Crumb[] = [{ label: `${drive[1]}\\`, path: `${drive[1]}\\` }];
  let sofar = `${drive[1]}\\`;
  const rest = text.slice(2).split(/[\\/]/).filter(Boolean);
  for (const part of rest) {
    sofar = sofar.endsWith("\\") ? `${sofar}${part}` : `${sofar}\\${part}`;
    out.push({ label: part, path: sofar });
  }
  return out;
}

/// One spelling per folder: Windows ignores case, the slash used and a slash at
/// the end.
function pathKey(path: string): string {
  return path.trim().replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
}

export function samePath(a: string, b: string): boolean {
  return pathKey(a) === pathKey(b);
}

/// The listed folder that is `path` or holds it, by whole names: `D:\Films`
/// does not hold `D:\Films2`. An exact match goes first.
export function folderHolding(path: string, folders: string[]): string | undefined {
  const key = pathKey(path);
  return (
    folders.find((folder) => pathKey(folder) === key) ??
    folders.find((folder) => key.startsWith(`${pathKey(folder)}\\`))
  );
}

/// The folder a file sits in, for telling two files with one name apart.
export function folderOf(path: string): string {
  const folder = path.slice(0, Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/")));
  return folder.endsWith(":") ? `${folder}\\` : folder;
}

/// A file size in the words of the list: 0 B, 4.2 MB, 1.2 GB.
export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const rounded = unit === 0 ? String(Math.round(value)) : value.toFixed(value >= 10 ? 0 : 1);
  return `${rounded} ${units[unit]}`;
}

/// A date in the short local form the list shows, never a time for a folder.
export function formatWhen(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/// The kind in the list's own words.
export function kindLabel(kind: string): string {
  if (kind === "folder") return "Folder";
  if (kind === "drive") return "Drive";
  if (kind === "playlist") return "Playlist";
  if (kind === "media") return "Media";
  return kind;
}

/// The line a list row shows, for the screen reader and the title text.
export function rowLabel(entry: { name: string; kind: string; size: number }): string {
  const size = formatSize(entry.size);
  return size ? `${entry.name} (${kindLabel(entry.kind)}, ${size})` : `${entry.name} (${kindLabel(entry.kind)})`;
}
