import { confirm } from "@tauri-apps/plugin-dialog";
import { api, type UpdateInfo } from "./api";
import { dismissToast, notify, ui } from "./state.svelte";

// The backend has one pending update and one verified download. Share the
// same state and operation guard between the startup toast and Settings.
export const updater = $state({
  info: null as UpdateInfo | null,
  note: "",
  phase: "" as "" | "checking" | "downloading" | "confirming" | "installing",
});

let downloaded = false;
let offerToast: number | undefined;

function clearOfferToast() {
  if (offerToast !== undefined) dismissToast(offerToast);
  offerToast = undefined;
}

function showOffer(text: string, label: string, run: () => void, tone: "ok" | "warn" = "ok") {
  const id = notify(text, {
    tone,
    ms: null,
    action: {
      label,
      run: () => {
        if (offerToast === id && ui.toasts.some((toast) => toast.id === id)) run();
      },
    },
  });
  offerToast = id;
}

export async function checkForUpdates(automatic = false, showToast = automatic) {
  if (updater.phase) return;
  updater.phase = "checking";
  dismissUpdate();
  try {
    const info = await api.updateCheck(automatic);
    updater.info = info;
    if (info) {
      updater.note = `Version ${info.version} is ready.`;
      if (showToast) showOffer(updater.note, "Update", () => void installUpdate(true));
    } else if (!automatic) {
      updater.note = "GoosePlayer is up to date.";
      if (showToast) notify(updater.note);
    }
  } catch (problem) {
    if (!automatic) {
      updater.note = String(problem);
      if (showToast) showOffer(updater.note, "Check again", () => void checkForUpdates(false, true), "warn");
    }
  } finally {
    updater.phase = "";
  }
}

export function dismissUpdate() {
  clearOfferToast();
  updater.info = null;
  downloaded = false;
}

export async function installUpdate(fromToast = false) {
  const info = updater.info;
  if (!info || updater.phase) return;
  clearOfferToast();
  try {
    if (!downloaded) {
      updater.phase = "downloading";
      updater.note = `Downloading version ${info.version}…`;
      const progress = fromToast ? notify(updater.note, { ms: null }) : undefined;
      try {
        await api.updateDownload();
        downloaded = true;
      } finally {
        if (progress !== undefined) dismissToast(progress);
      }
    }
    updater.phase = "confirming";
    updater.note = `Version ${info.version} is downloaded and verified.`;
    const install = await confirm(`Install GoosePlayer ${info.version}? GoosePlayer will close to install the update.`, {
      title: "Install update",
      okLabel: "Install update",
      cancelLabel: "Cancel",
    });
    if (install !== true) {
      if (fromToast) showOffer(updater.note, "Install update", () => void installUpdate(true));
      return;
    }
    updater.phase = "installing";
    updater.note = "Installing…";
    // The backend may consume the pending update even if the installer fails.
    dismissUpdate();
    await api.updateInstall();
  } catch (problem) {
    updater.note = String(problem);
    if (fromToast) {
      if (!updater.info) {
        showOffer(updater.note, "Check again", () => void checkForUpdates(false, true), "warn");
      } else {
        showOffer(updater.note, "Retry", () => void installUpdate(true), "warn");
      }
    }
  } finally {
    updater.phase = "";
  }
}
