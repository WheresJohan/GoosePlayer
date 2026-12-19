/**
 * Ask the owner a yes/no question.
 *
 * The tauri-plugin-dialog plugin replaces `window.confirm` with an async call
 * that returns a Promise (it shows the native box through
 * `plugin:dialog|message`). A plain browser returns a boolean. Every guard in
 * the app must therefore await the answer: a Promise is truthy, so a
 * synchronous `if (!window.confirm(...))` can never decline — with the plugin
 * active, "Cancel" cleared the rows while the box was still open (Phase 6
 * live review, 2026-12-08).
 *
 * Only an explicit `true` is a yes. Cancel, dismissal and a failed call are a
 * no, so nothing is destroyed by a box the owner did not approve.
 */
export async function askOwner(message: string): Promise<boolean> {
  try {
    const answer = await Promise.resolve(window.confirm(message));
    return answer === true;
  } catch {
    return false;
  }
}
