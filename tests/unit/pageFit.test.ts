import { afterEach, describe, expect, it, vi } from "vitest";
import { frameHeight, roomFor, watchRoom } from "$lib/pageFit";

describe("the height of a page's frame", () => {
  it("is the page's, its border included, up to the room there is", () => {
    expect(frameHeight(500, 700)).toBe(502);
    expect(frameHeight(500.2, 700)).toBe(503);
    expect(frameHeight(698, 700)).toBe(700);
    expect(frameHeight(699, 700)).toBe(700);
    expect(frameHeight(9000, 700)).toBe(700);
  });

  it("is never too short to read", () => {
    expect(frameHeight(20, 700)).toBe(120);
    expect(frameHeight(500, 40)).toBe(120);
  });

  it("is all the room until the page has reported", () => {
    expect(frameHeight(null, 700)).toBe(700);
  });
});

describe("the room for a frame", () => {
  afterEach(() => {
    document.body.replaceChildren();
    vi.unstubAllGlobals();
  });

  /** A pane with a bar over its top, and a frame in a padded box. */
  function pane(tall: number) {
    document.body.innerHTML =
      '<div id="pane" style="overflow-y:auto"><div id="bar" style="position:sticky"></div>' +
      '<p></p><div style="padding:12px 16px 24px"><section><iframe></iframe></section></div></div>';
    const pane = document.getElementById("pane")!;
    const size = { tall };
    Object.defineProperty(pane, "clientHeight", { get: () => size.tall });
    document.getElementById("bar")!.getBoundingClientRect = () => ({ height: 30.5 }) as DOMRect;
    return { pane, size, frame: document.querySelector("iframe")! };
  }

  it("is the pane's height less the bar over it and the padding around the frame", () => {
    expect(roomFor(pane(800).frame)).toBe(Math.floor(800 - 30.5 - 36));
  });

  it("is told again as the pane is resized, and not while it is not laid out", () => {
    let resized = () => {};
    const disconnect = vi.fn();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(told: () => void) {
          resized = told;
        }
        observe() {}
        disconnect = disconnect;
      },
    );
    const { size, frame } = pane(800);
    const told: number[] = [];
    const stop = watchRoom(frame, (room) => told.push(room));
    size.tall = 600;
    resized();
    size.tall = 0;
    resized();
    expect(told).toEqual([733, 533]);
    stop();
    expect(disconnect).toHaveBeenCalled();
  });
});
