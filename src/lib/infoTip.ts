/**
 * Coordinates open InfoTip tooltips with enclosing popovers and menus so that
 * pressing Escape dismisses an open tooltip first and leaves the menu open.
 */

const openTips = new Set<() => void>();

export function registerOpenInfoTip(dismiss: () => void): () => void {
  openTips.add(dismiss);
  return () => {
    openTips.delete(dismiss);
  };
}

export function hasOpenInfoTip(): boolean {
  return openTips.size > 0;
}
