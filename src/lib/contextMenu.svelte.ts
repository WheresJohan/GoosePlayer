/**
 * The one right-click menu of the app. A target calls `openContextMenu` from
 * its `contextmenu` handler; `ContextMenu.svelte` in App shows it. Windows
 * raises the same event for the Menu key and Shift+F10.
 */

export interface MenuItem {
  label: string;
  run: () => void;
  disabled?: boolean;
}

export interface ContextMenuState {
  label: string;
  groups: MenuItem[][];
  x: number;
  y: number;
  /** Gets the focus back when the menu closes. */
  returnFocus: HTMLElement | null;
}

export const contextMenu = $state<{ current: ContextMenuState | null }>({ current: null });

/** The menu key reports no right button, so it needs its own position. */
export function fromKeyboard(event: MouseEvent): boolean {
  return event.button !== 2;
}

/** Show `groups` (a line between each) for the target named `label`. */
export function openContextMenu(
  event: MouseEvent,
  label: string,
  groups: MenuItem[][],
  anchor: Element | null = event.currentTarget as Element | null,
) {
  event.preventDefault();
  event.stopPropagation();
  let { clientX: x, clientY: y } = event;
  if (fromKeyboard(event) && anchor) {
    const box = anchor.getBoundingClientRect();
    x = box.left + Math.min(24, box.width / 2);
    y = box.top + Math.min(24, box.height / 2);
  }
  contextMenu.current = {
    label,
    groups: groups.filter((group) => group.length > 0),
    x,
    y,
    returnFocus: document.activeElement as HTMLElement | null,
  };
}

export function closeContextMenu() {
  const back = contextMenu.current?.returnFocus;
  contextMenu.current = null;
  if (back?.isConnected) back.focus({ preventScroll: true });
}
