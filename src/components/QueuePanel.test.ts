import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS, type OpenPlan, type QueueItem } from "../lib/types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: unknown): Promise<unknown> => null),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => undefined }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    theme: async () => "dark",
    onThemeChanged: async () => () => undefined,
    setTitle: async () => undefined,
  }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => null }));
vi.mock("tauri-plugin-libmpv-api", () => ({
  listenEvents: async () => () => undefined,
  observeProperties: async () => () => undefined,
}));

import QueuePanel from "./QueuePanel.svelte";
import { player } from "../lib/player.svelte";
import { queueStore } from "../lib/queueStore";
import { ui } from "../lib/state.svelte";

type Row = { id: number; source: string; title: string; position: number; kind?: string; duration?: number | null };

let saved: Row[] = [];
let plans = new Map<string, OpenPlan>();
let nextId = 1;
let failWrites = false;

function item(path: string, name: string, kind?: QueueItem["kind"]): QueueItem {
  return { path, name, duration: 100, kind };
}

function planFor(items: QueueItem[], index = 0, folder = "C:\\Media"): OpenPlan {
  return { kind: "video", queue: items, index, folder };
}

beforeEach(() => {
  saved = [];
  nextId = 1;
  failWrites = false;
  plans = new Map();
  ui.toasts = [];
  ui.countdown = null;
  queueStore.clearPlayback();
  queueStore.state = { entries: [], currentIndex: -1, loading: false, error: null };
  player.queue = [];
  player.queueIndex = -1;
  player.hasFile = false;
  player.path = "";
  player.name = "";
  player.title = "";
  player.position = 0;
  player.duration = 0;
  player.settings = structuredClone(DEFAULT_SETTINGS);
  mocks.invoke.mockReset();
  mocks.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "queue_get") return saved.map((row) => ({ ...row }));
    if (command === "queue_set") {
      if (failWrites) throw new Error("disk full");
      const items = (args as { items: { source: string; title: string; kind?: string; duration?: number | null }[] }).items;
      saved = items.map((entry, index) => ({
        id: nextId++,
        source: entry.source,
        title: entry.title,
        position: index,
        kind: entry.kind ?? "",
        duration: entry.duration ?? null,
      }));
      return saved.map((row) => ({ ...row }));
    }
    if (command === "plan_open") {
      const path = (args as { path: string }).path;
      const plan = plans.get(path);
      if (!plan) throw new Error(`no plan for ${path}`);
      return structuredClone(plan);
    }
    if (command === "yt_resolve") {
      return {
        kind: "playlist",
        playlist: {
          title: "List",
          truncated: false,
          entries: [{ title: "Video Y", url: "https://www.youtube.com/watch?v=yyyyyyyyyyy" }],
        },
      };
    }
    return null;
  });
});

afterEach(() => {
  cleanup();
});

const names = () => player.queue.map((entry) => entry.name);
const titles = () => queueStore.state.entries.map((entry) => entry.title);
import SettingsPanel from './SettingsPanel.svelte';
it('review: a failed verification read must not announce clear success',async()=>{
  vi.stubGlobal('confirm',()=>true);
  player.history=[{id:1,source:'A',title:'A',position:35,duration:90,kind:'file',updated:10}];
  mocks.invoke.mockImplementation(async command=>{
    if(command==='history_clear_in_progress')return 1;
    if(command==='history_in_progress')throw Error('database unavailable');
    return null;
  });
  const view=render(SettingsPanel);await fireEvent.click(view.getByText('Clear recent videos'));
  await waitFor(()=>expect(mocks.invoke).toHaveBeenCalledWith('history_in_progress',{limit:20}));
  await waitFor(()=>expect(ui.toasts.length).toBeGreaterThan(0));
  console.log('result',ui.toasts.map(x=>x.text));
  vi.unstubAllGlobals();
  expect(ui.toasts.map(x=>x.text)).not.toContain('Recent videos cleared.');
});

async function setupReview() {
  const rows = ['A','B','C'].map(n=>item(`C:\\Media\\${n}.mkv`,n));
  plans.set(rows[0].path,planFor(rows));
  await player.openPath(rows[0].path);
  await queueStore.load();
  expect(saved.map(x=>x.title)).toEqual(['A','B','C']);
}
it('extra: first write succeeds while the second is pending and fails', async () => {
  await setupReview();
  const original = mocks.invoke.getMockImplementation()!;
  let saves = 0;
  mocks.invoke.mockImplementation(async (command, args) => {
    if (command === "queue_set" && ++saves === 2) throw Error("disk full");
    return original(command, args);
  });
  await Promise.all([queueStore.reorder(2, 1), queueStore.reorder(1, 0)]);
  expect(saves).toBe(2);
  expect(saved.map((x) => x.title)).toEqual(["A", "C", "B"]);
  expect(names()).toEqual(saved.map((x) => x.title));
  expect(titles()).toEqual(saved.map((x) => x.title));
});

it('extra: first write fails while the second succeeds', async () => {
  await setupReview();
  const original = mocks.invoke.getMockImplementation()!;
  let saves = 0;
  mocks.invoke.mockImplementation(async (command, args) => {
    if (command === "queue_set" && ++saves === 1) throw Error("disk full");
    return original(command, args);
  });
  await Promise.all([queueStore.reorder(2, 1), queueStore.reorder(1, 0)]);
  expect(saves).toBe(2);
  expect(saved.map((x) => x.title)).toEqual(["C", "A", "B"]);
  expect(names()).toEqual(saved.map((x) => x.title));
  expect(titles()).toEqual(saved.map((x) => x.title));
});

it('review: two rejected writes roll back to SQLite',async()=>{
  await setupReview();failWrites=true;
  await Promise.all([queueStore.reorder(2,1),queueStore.reorder(1,0)]);
  expect(names()).toEqual(saved.map(x=>x.title));
});
it('review: countdown already showing when the order changes',async()=>{
  await setupReview();player.duration=100;player.position=95;player.paused=true;
  (player as any).updateCountdown();expect(ui.countdown?.name).toBe('B');
  await queueStore.reorder(2,1);
  expect(ui.countdown?.name).toBe('C');
});
it('review: selecting C while a failed save is pending keeps C selected',async()=>{
  await setupReview();let reject!: (e:Error)=>void;
  mocks.invoke.mockImplementationOnce(()=>new Promise((_,no)=>{reject=no;}));
  const pending=queueStore.reorder(2,1);await Promise.resolve();
  await queueStore.play(1);expect(player.path).toContain('C.mkv');
  reject(Error('disk full'));await pending;
  expect(player.currentTrack?.name).toBe('C');
});
it('review: Home then reload retains helper kind',async()=>{
  const url='https://www.youtube.com/watch?v=yyyyyyyyyyy';
  queueStore.replaceFromPlayback([item(url,'Clip','yt')],0);
  await queueStore.load();expect(player.queue[0].kind).toBe('yt');
  await player.goHome();await queueStore.load();
  expect(player.queue[0].kind).toBe('yt');
});

describe("queue edits control the live playback queue", () => {
  it("moves C before B: panel, saved queue, countdown, Next and Previous agree", async () => {
    const A = item("C:\\Media\\A.mkv", "A");
    const B = item("C:\\Media\\B.mkv", "B");
    const C = item("C:\\Media\\C.mkv", "C");
    plans.set(A.path, planFor([A, B, C]));
    mocks.invoke.mockImplementation(async (command: string, args?: unknown) => {
      if (command === "plan_open") return structuredClone(plans.get((args as { path: string }).path)!);
      if (command === "queue_get") return saved.map((row) => ({ ...row }));
      if (command === "queue_set") {
        const items = (args as { items: { source: string; title: string; kind?: string; duration?: number | null }[] }).items;
        saved = items.map((entry, index) => ({ id: nextId++, source: entry.source, title: entry.title, position: index, kind: entry.kind ?? "", duration: entry.duration ?? null }));
        return saved.map((row) => ({ ...row }));
      }
      return null;
    });
    const onplay = (index: number) => void queueStore.play(index);
    const view = render(QueuePanel, { props: { onplay } });
    await waitFor(() => expect(queueStore.state.loading).toBe(false));

    await player.openPath(A.path);
    await waitFor(() => expect(saved.map((row) => row.title)).toEqual(["A", "B", "C"]));
    expect(titles()).toEqual(["A", "B", "C"]);
    expect(player.path).toBe(A.path);
    expect(player.queueIndex).toBe(0);

    await fireEvent.click(view.getByLabelText("Move C up"));
    await waitFor(() => expect(titles()).toEqual(["A", "C", "B"]));
    await waitFor(() => expect(saved.map((row) => row.title)).toEqual(["A", "C", "B"]));
    expect(names()).toEqual(["A", "C", "B"]);
    expect(player.queueIndex).toBe(0);
    expect(player.currentTrack?.name).toBe("A");
    expect(view.container.querySelector('[role="option"][aria-selected="true"]')?.textContent).toContain("A");

    player.duration = 100;
    player.position = 95;
    (player as unknown as { updateCountdown(): void }).updateCountdown();
    expect(ui.countdown?.name).toBe("C");
    expect(ui.countdown?.target).toBe(1);

    await player.nextFile();
    expect(player.path).toBe(C.path);
    expect(player.currentTrack?.name).toBe("C");
    await player.prevFile();
    expect(player.path).toBe(A.path);
    expect(player.currentTrack?.name).toBe("A");

    // Double-clicking C plays that occurrence in the existing list (no openPath/plan rebuild).
    const planCalls = mocks.invoke.mock.calls.filter((call) => call[0] === "plan_open").length;
    const rowC = Array.from(view.container.querySelectorAll<HTMLElement>("li.queue-item")).find((row) =>
      row.textContent?.includes("C"),
    )!;
    await fireEvent.dblClick(rowC);
    await waitFor(() => expect(player.path).toBe(C.path));
    expect(mocks.invoke.mock.calls.filter((call) => call[0] === "plan_open").length).toBe(planCalls);
    expect(names()).toEqual(["A", "C", "B"]);

    // Reopening the panel reloads the saved order from storage.
    view.unmount();
    const reopened = render(QueuePanel, { props: { onplay } });
    await waitFor(() => expect(titles()).toEqual(["A", "C", "B"]));
    const reopenedTitles = Array.from(reopened.container.querySelectorAll(".queue-title")).map((el) => el.textContent);
    expect(reopenedTitles).toEqual(["A", "C", "B"]);
    expect(names()).toEqual(["A", "C", "B"]);
  });

  it("keeps the playing occurrence through moving the current row and duplicate paths", async () => {
    const items = [
      item("C:\\Media\\X.mkv", "One"),
      item("C:\\Media\\X.mkv", "Two"),
      item("C:\\Media\\Y.mkv", "Three"),
    ];
    player.queue = items;
    player.queueIndex = 0;
    player.path = items[0].path;
    player.hasFile = true;
    queueStore.replaceFromPlayback(items, 0);

    await queueStore.reorder(1, 0); // Two moves ahead of One; One is still playing.
    expect(names()).toEqual(["Two", "One", "Three"]);
    expect(player.queueIndex).toBe(1);
    expect(player.currentTrack?.name).toBe("One");
    expect(queueStore.state.currentIndex).toBe(1);

    await queueStore.reorder(1, 2); // Move the playing row itself to the end.
    expect(names()).toEqual(["Two", "Three", "One"]);
    expect(player.queueIndex).toBe(2);
    expect(player.currentTrack?.name).toBe("One");
    expect(queueStore.state.currentIndex).toBe(2);
    // The duplicate path's other occurrence is a distinct entry.
    expect(queueStore.state.entries.map((entry) => entry.uid).filter((uid) => uid !== undefined).length).toBe(3);
  });

  it("synchronizes mixed-folder playlists and preserves helper-backed entries through moves", async () => {
    const A = item("C:\\Folder1\\A.mkv", "A");
    const B = item("C:\\Folder2\\B.mkv", "B");
    plans.set(A.path, planFor([A, B], 0, "C:\\Folder1"));
    await player.openPath(A.path);
    expect(player.folder).toBe("C:\\Folder1");
    await player.addYtPlaylist("list");
    expect(player.queue[2].kind).toBe("yt");
    expect(queueStore.state.entries[2].kind).toBe("yt");

    await queueStore.reorder(2, 0);
    expect(names()).toEqual(["Video Y", "A", "B"]);
    expect(player.queue[0].kind).toBe("yt");
    expect(queueStore.state.entries[0].kind).toBe("yt");
    expect(player.path).toBe(A.path);
    expect(player.queueIndex).toBe(1);
    expect(saved.map((row) => row.title)).toEqual(["Video Y", "A", "B"]);
  });

  it("natural sort reorders both views and keeps the playing occurrence selected", async () => {
    const items = [
      item("C:\\Media\\Episode 10.mkv", "Episode 10"),
      item("C:\\Media\\Episode 2.mkv", "Episode 2"),
      item("C:\\Media\\Episode 1.mkv", "Episode 1"),
    ];
    player.queue = items;
    player.queueIndex = 0;
    player.path = items[0].path;
    player.hasFile = true;
    queueStore.replaceFromPlayback(items, 0);

    await queueStore.sortNaturally();
    expect(titles()).toEqual(["Episode 1", "Episode 2", "Episode 10"]);
    expect(names()).toEqual(["Episode 1", "Episode 2", "Episode 10"]);
    expect(player.queueIndex).toBe(2);
    expect(player.currentTrack?.name).toBe("Episode 10");
    expect(queueStore.state.currentIndex).toBe(2);
    expect(saved.map((row) => row.title)).toEqual(["Episode 1", "Episode 2", "Episode 10"]);
  });

  it("rolls both views back and shows an error when persistence fails", async () => {
    const A = item("C:\\Media\\A.mkv", "A");
    const B = item("C:\\Media\\B.mkv", "B");
    player.queue = [A, B];
    player.queueIndex = 0;
    player.path = A.path;
    player.hasFile = true;
    queueStore.replaceFromPlayback([A, B], 0);
    await waitFor(() => expect(saved.length).toBe(2));

    failWrites = true;
    const view = render(QueuePanel, {
      props: { onplay: (index: number) => void queueStore.play(index) },
    });
    await waitFor(() => expect(queueStore.state.loading).toBe(false));
    await fireEvent.click(view.getByLabelText("Move B up"));
    await waitFor(() => expect(queueStore.state.error).toContain("disk full"));
    expect(titles()).toEqual(["A", "B"]);
    expect(names()).toEqual(["A", "B"]);
    expect(player.queueIndex).toBe(0);
    expect(view.getByRole("alert").textContent).toContain("disk full");
    expect(saved.map((row) => row.title)).toEqual(["A", "B"]);
  });
});
