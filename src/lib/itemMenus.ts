/** What the right-click menu offers for each kind of item. */
import { tick } from "svelte";
import type { BrowseEntry } from "./api";
import type { MenuItem } from "./contextMenu.svelte";
import { historyApi, type HistoryEntry } from "./history";
import { player } from "./player.svelte";
import { isYouTubeWatchUrl } from "./queue";
import { queueStore } from "./queueStore";
import { notify } from "./state.svelte";
import { isStreamUrl, type QueueItem } from "./types";

/** Queue actions need a queue: adding to an empty one would start playback.
 * `volume` is the disk of a history entry, empty when the entry has none. */
function queueGroup(
  path: string,
  name: string,
  duration: number | null = null,
  volume?: string,
): MenuItem[] {
  if (!player.queue.length) return [];
  if (volume !== undefined && !isStreamUrl(path)) {
    const checked: QueueItem = { path, name, duration, kind: volume ? `disk:${volume}` : "file" };
    const enqueue = (playNext: boolean) => () =>
      void player.enqueueChecked(checked, playNext, checked.kind === "file" ? "library" : checked.kind);
    return [
      { label: "Play next", run: enqueue(true) },
      { label: "Add to queue", run: enqueue(false) },
    ];
  }
  const kind = isYouTubeWatchUrl(path) ? "yt" : isStreamUrl(path) ? "url" : "file";
  const item: QueueItem = { path, name, duration, kind };
  return [
    { label: "Play next", run: () => void player.enqueueItem(item, true) },
    { label: "Add to queue", run: () => void player.enqueueItem(item) },
  ];
}

function showInFolder(path: string): MenuItem[] {
  return isStreamUrl(path)
    ? []
    : [{ label: "Show in folder", run: () => void player.revealFolder(path) }];
}

/** After a removal the focused row is gone: focus the one in its place. */
function focusNeighbour(trigger: Element | null): () => Promise<void> {
  const row = trigger?.closest("li, [role='listitem']");
  const list = row?.parentElement;
  const index = row && list ? Array.from(list.children).indexOf(row) : -1;
  return async () => {
    await tick();
    if (!list || index < 0 || document.activeElement !== document.body) return;
    const next = list.children[Math.min(index, list.children.length - 1)];
    next?.querySelector<HTMLElement>("button")?.focus();
  };
}

export function recentMenu(
  entry: HistoryEntry,
  trigger: Element | null,
  play: () => void,
  onremoved: () => void = () => undefined,
): MenuItem[][] {
  const refocus = focusNeighbour(trigger);
  const remove = async () => {
    try {
      await historyApi.removeRecent(entry.id);
    } catch (error) {
      notify(`Could not remove it from Recent: ${error}`, { tone: "warn", ms: 4000 });
      return;
    }
    player.history = player.history.filter((item) => item.id !== entry.id);
    onremoved();
    await refocus();
    await player.refreshHistory();
  };
  return [
    [{ label: entry.position > 0 ? "Resume" : "Play", run: play }],
    queueGroup(entry.source, entry.title || entry.source, entry.duration || null, entry.volume),
    showInFolder(entry.source),
    [{ label: "Remove from Recent", run: () => void remove() }],
  ];
}

export function browseMenu(row: Pick<BrowseEntry, "kind" | "path" | "name">, open: () => void): MenuItem[][] {
  if (row.kind === "folder" || row.kind === "drive") {
    return [
      [{ label: "Open", run: open }],
      [{ label: "Open in File Explorer", run: () => void player.revealFolder(row.path) }],
    ];
  }
  if (row.kind === "playlist") {
    return [[{ label: "Open playlist", run: open }], showInFolder(row.path)];
  }
  return [[{ label: "Play", run: open }], queueGroup(row.path, row.name), showInFolder(row.path)];
}

export function libraryMenu(
  row: { path: string; title: string },
  play: () => void,
  fixMatch: () => void,
  onchecked: () => void = () => undefined,
): MenuItem[][] {
  const item: QueueItem = { path: row.path, name: row.title, duration: null, kind: "library" };
  const enqueue = (playNext: boolean) => () =>
    void player.enqueueLibraryItem(item, playNext).then(onchecked);
  return [
    [{ label: "Play", run: play }],
    player.queue.length
      ? [
          { label: "Play next", run: enqueue(true) },
          { label: "Add to queue", run: enqueue(false) },
        ]
      : [],
    showInFolder(row.path),
    [{ label: "Fix match…", run: fixMatch }],
  ];
}

export function queueMenu(item: QueueItem, index: number, play: (index: number) => void): MenuItem[][] {
  const current = index === player.queueIndex;
  // Reorders preserve occurrence ids. A replacement gives every row a new
  // id, so an old menu must never fall back to another copy of the path.
  const entry = queueStore.state.entries[index];
  const uid = entry?.source === item.path ? entry.uid : undefined;
  const onItem = (action: (at: number) => void) => () => {
    const at = uid === undefined
      ? player.queue.indexOf(item)
      : queueStore.state.entries.findIndex(row => row.uid === uid);
    if (at >= 0 && player.queue[at]?.path === item.path) action(at);
  };
  return [
    [
      { label: "Play now", disabled: current, run: onItem((at) => {
        if (at !== player.queueIndex) play(at);
      }) },
      {
        label: "Play next",
        disabled: current || player.queueIndex < 0,
        run: onItem((at) => player.playNextQueueIndex(at)),
      },
    ],
    [
      { label: "To top", disabled: index === 0, run: onItem((at) => player.moveQueueIndex(at, 0)) },
      { label: "Move up", disabled: index === 0, run: onItem((at) => player.moveQueueIndex(at, at - 1)) },
      {
        label: "Move down",
        disabled: index === player.queue.length - 1,
        run: onItem((at) => player.moveQueueIndex(at, at + 1)),
      },
    ],
    showInFolder(item.path),
    [
      {
        label: "Remove from queue",
        disabled: current,
        run: onItem((at) => {
          if (at !== player.queueIndex) player.removeQueueIndex(at);
        }),
      },
    ],
  ];
}
