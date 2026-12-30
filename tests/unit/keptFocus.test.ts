import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { meant } from "$lib/keptFocus";

describe("presses that were meant", () => {
  let node: HTMLElement;
  let guard: { destroy(): void };
  const heard = vi.fn();
  beforeEach(() => {
    node = document.createElement("div");
    node.innerHTML = `<button class="s-btn">Approve</button><button class="s-row">A computer</button><input />`;
    document.body.append(node);
    guard = meant(node);
    heard.mockClear();
    for (const one of node.children) for (const type of ["keydown", "click"]) one.addEventListener(type, heard);
  });
  afterEach(() => {
    guard.destroy();
    node.remove();
  });
  const key = (at: number, key: string, fields: KeyboardEventInit = {}) =>
    node.children[at].dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...fields }));
  const click = (at: number, detail: number) =>
    node.children[at].dispatchEvent(new MouseEvent("click", { detail, bubbles: true, cancelable: true }));

  it("are not a held Enter, nor a held Space on a button", () => {
    expect(key(0, "Enter", { repeat: true })).toBe(false);
    expect(key(0, " ", { repeat: true })).toBe(false);
    expect(key(2, "Enter", { repeat: true })).toBe(false);
    expect(heard).not.toHaveBeenCalled();
    key(0, "Enter");
    key(2, " ", { repeat: true });
    key(2, "a", { repeat: true });
    expect(heard).toHaveBeenCalledTimes(3);
  });

  it("are not the Enter that ends a composition, which still ends it", () => {
    expect(key(2, "Enter", { isComposing: true })).toBe(true);
    expect(heard).not.toHaveBeenCalled();
  });

  it("are not the second click of two, but on a row that opens and closes", () => {
    click(0, 1);
    click(0, 2);
    expect(heard).toHaveBeenCalledTimes(1);
    click(1, 2);
    expect(heard).toHaveBeenCalledTimes(2);
  });
});
