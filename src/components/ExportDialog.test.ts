import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { exportClip, exportCancel, exportStatus, notify } = vi.hoisted(() => ({
  exportClip: vi.fn(),
  exportCancel: vi.fn(),
  exportStatus: vi.fn(),
  notify: vi.fn(),
}));

vi.mock("../lib/api", () => ({
  api: {
    exportClip: (...args: unknown[]) => exportClip(...args),
    exportCancel: () => exportCancel(),
    exportStatus: () => exportStatus(),
  },
}));
vi.mock("../lib/player.svelte", () => ({
  player: { abA: 1, abB: 4 },
}));
vi.mock("../lib/state.svelte", () => ({
  notify: (...args: unknown[]) => notify(...args),
  closeDialog: vi.fn(),
}));
vi.mock("../lib/updater.svelte", () => ({ checkForUpdates: vi.fn() }));

import ExportDialog from "./ExportDialog.svelte";

function deferred() {
  let resolve!: (value: unknown) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

beforeEach(() => {
  exportClip.mockReset();
  exportCancel.mockReset();
  exportStatus.mockReset();
  notify.mockReset();
  exportStatus.mockResolvedValue({ running: false, progress: 0, output: null, message: "" });
  exportCancel.mockResolvedValue({ running: true, progress: 0.2, output: null, message: "Exporting" });
});

afterEach(cleanup);

describe("Export dialog cancellation", () => {
  it('extra: cancel a running export on reopen then cancel a new export', async () => {
    exportStatus.mockResolvedValueOnce({ running: true, progress: 0.3, output: null, message: 'Exporting' })
      .mockResolvedValue({ running: false, progress: 0, output: null, message: 'Cancelled' });
    const view = render(ExportDialog);
    await fireEvent.click(await view.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(view.queryByRole('button', { name: 'Cancel' })).toBeNull(), { timeout: 2000 });
    expect(exportCancel).toHaveBeenCalledTimes(1);
    const next = deferred();
    exportClip.mockReturnValue(next.promise);
    const button = view.getByRole('button', { name: /Export/ });
    await fireEvent.click(button);
    const cancel = await view.findByRole('button', { name: 'Cancel' });
    expect(cancel.hasAttribute('disabled')).toBe(false);
    await fireEvent.click(cancel);
    next.resolve({ message: 'Saved' });
    expect(exportCancel).toHaveBeenCalledTimes(2);
  });

  it("waits for the export outcome before showing its message", async () => {
    const clip = deferred();
    exportClip.mockReturnValue(clip.promise);
    const view = render(ExportDialog);
    const exportButton = await view.findByRole("button", { name: /Export/ });
    await waitFor(() => expect(exportButton.hasAttribute("disabled")).toBe(false));
    await fireEvent.click(exportButton);
    await waitFor(() => expect(exportClip).toHaveBeenCalledTimes(1));
    await fireEvent.click(view.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(exportCancel).toHaveBeenCalledTimes(1));
    const before = view.container.textContent ?? "";
    expect(before).not.toContain("Cancelled. The partial file is gone.");
    expect(before).toContain("Cancelling");

    clip.reject(new Error("The export was cancelled; the partial file is gone."));
    await waitFor(() => expect(view.container.textContent ?? "").toContain("cancelled"));
    expect(notify).toHaveBeenCalledWith(expect.stringContaining("cancelled"), expect.objectContaining({ tone: "warn" }));
  });

  it("reports a real save when replacement won the race with Cancel", async () => {
    const clip = deferred();
    exportClip.mockReturnValue(clip.promise);
    const view = render(ExportDialog);
    const exportButton = await view.findByRole("button", { name: /Export/ });
    await waitFor(() => expect(exportButton.hasAttribute("disabled")).toBe(false));
    await fireEvent.click(exportButton);
    await waitFor(() => expect(exportClip).toHaveBeenCalledTimes(1));
    await fireEvent.click(view.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(exportCancel).toHaveBeenCalledTimes(1));
    clip.resolve({ path: "C:\\clip.mkv", bytes: 4096, format: "Original", message: "Saved 3.0 s (marked: 3.0 s)." });
    await waitFor(() => expect(view.container.textContent ?? "").toContain("Saved 3.0 s"));
    expect(view.container.textContent ?? "").not.toContain("Cancelled. The partial file is gone.");
    expect(notify).toHaveBeenCalledWith("Saved 3.0 s (marked: 3.0 s).", expect.objectContaining({ tone: "ok" }));
  });
});
