/**
 * Command palette registry + fuzzy search.
 * Pure helpers only: no Svelte or Tauri imports so this is safe in tests.
 */

export interface Command {
  /** Stable id, unique in the registry. */
  id: string;
  /** Short label shown in the palette. */
  title: string;
  /** Optional group heading; commands keep insertion order inside a group. */
  group?: string;
  /** Extra words to match (aliases, e.g. "fullscreen" for "Full screen"). */
  keywords?: string[];
  /** Optional keyboard chord hint, e.g. "Ctrl+O". */
  shortcut?: string;
  /** Set by an integrating app to hide unavailable commands. */
  enabled?: boolean;
}

export interface ScoredCommand {
  command: Command;
  score: number;
  /** Indices in the haystack that matched, for highlighting. */
  positions: number[];
}

/** Build a registry from an ordered list; keeps first definition of an id. */
export function createRegistry(commands: Command[]): Command[] {
  const seen = new Set<string>();
  const result: Command[] = [];
  for (const command of commands) {
    if (!command || !command.id || seen.has(command.id)) continue;
    seen.add(command.id);
    result.push(command);
  }
  return result;
}

function normalise(value: string): string {
  return value.toLocaleLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, "");
}

/**
 * Subsequence fuzzy match. Returns score + positions, or null when `query`
 * is not a subsequence of `text`. Earlier / adjacent / word-start matches
 * score higher so "gt" ranks "Go to time" above "Goto settings".
 */
export function fuzzyMatch(text: string, query: string): { score: number; positions: number[] } | null {
  const haystack = normalise(text);
  const needle = normalise(query);
  if (!needle) return { score: 0, positions: [] };

  const positions: number[] = [];
  let score = 0;
  let index = 0;
  let previous = -2;

  for (const char of needle) {
    const found = haystack.indexOf(char, index);
    if (found < 0) return null;
    positions.push(found);
    // Base: earlier matches rank higher.
    score += 100 - Math.min(found, 80);
    if (found === previous + 1) score += 40; // contiguous run
    if (found === 0 || /[\s\-_/:.]/.test(haystack[found - 1])) score += 25; // word start
    previous = found;
    index = found + 1;
  }
  // Tighter matches (smaller span) rank higher.
  score -= (positions[positions.length - 1] - positions[0]) * 2;
  if (haystack === needle) score += 200;
  else if (haystack.startsWith(needle)) score += 80;
  return { score, positions };
}

function bestMatch(command: Command, query: string): { score: number; positions: number[] } | null {
  const candidates = [command.title, ...(command.keywords ?? []), command.id];
  let best: { score: number; positions: number[] } | null = null;
  for (const candidate of candidates) {
    const match = fuzzyMatch(candidate, query);
    if (match && (!best || match.score > best.score)) best = match;
  }
  return best;
}

/**
 * Filter + rank an ordered registry. `enabled === false` is always excluded.
 * Empty query returns all enabled commands in insertion order (score 0).
 */
export function searchCommands(commands: Command[], query: string): ScoredCommand[] {
  const needle = query.trim();
  const results: ScoredCommand[] = [];
  for (const command of commands) {
    if (command.enabled === false) continue;
    if (!needle) {
      results.push({ command, score: 0, positions: [] });
      continue;
    }
    const match = bestMatch(command, needle);
    if (match) results.push({ command, score: match.score, positions: match.positions });
  }
  if (needle) results.sort((a, b) => b.score - a.score);
  return results;
}

export interface CommandGroup {
  name: string;
  commands: ScoredCommand[];
}

/** Group a ranked result list, keeping group order stable and scores descending inside. */
export function groupCommands(results: ScoredCommand[]): CommandGroup[] {
  const groups: CommandGroup[] = [];
  const index = new Map<string, CommandGroup>();
  for (const result of results) {
    const name = result.command.group ?? "Commands";
    let group = index.get(name);
    if (!group) {
      group = { name, commands: [] };
      index.set(name, group);
      groups.push(group);
    }
    group.commands.push(result);
  }
  return groups;
}

/** Flatten groups back to a linear list for arrow-key navigation. */
export function flattenGroups(groups: CommandGroup[]): ScoredCommand[] {
  return groups.flatMap((group) => group.commands);
}
