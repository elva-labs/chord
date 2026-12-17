import { describe, expect, it } from "vitest";
import { fitted, unfitted, type Fit } from "$lib/pageFit";

const PANE = 800;

/** Draws a page `tall(frame)` high until its frame settles, as the page
    reports after each resize. Gives the frame's heights on the way. */
function settle(tall: (frame: number) => number, fit: Fit = unfitted(null)) {
  const heights = [fit.height ?? PANE];
  for (let i = 0; i < 12; i++) {
    const frame = heights.at(-1)! - 2;
    fit = fitted(fit, { height: tall(frame), frame });
    const next = fit.height ?? PANE;
    if (next === heights.at(-1)) return { fit, heights };
    heights.push(next);
  }
  throw new Error(`never settled: ${heights.join(", ")}`);
}

describe("the height of a presented page's frame", () => {
  it("is the page's own when the frame does not change it", () => {
    expect(settle(() => 500).heights).toEqual([PANE, 502]);
    expect(settle(() => 1500).heights).toEqual([PANE, 1502]);
    expect(settle(() => 20).heights).toEqual([PANE, 120]);
    expect(settle(() => 9000).heights).toEqual([PANE, 2400]);
  });

  it.each([
    ["a stage as tall as the viewport", (frame: number) => frame + 16],
    ["a stage a pixel taller than its frame", (frame: number) => frame + 3],
    ["a stage with more after it", (frame: number) => frame + 600],
    ["a stage with more after it than the bound", (frame: number) => frame + 4000],
    ["a card half the viewport", (frame: number) => frame / 2 + 16],
    ["padding by the viewport", (frame: number) => frame * 0.2 + 900],
    ["two viewports", (frame: number) => frame * 2 + 16],
  ])("is the pane's for %s", (_, tall) => {
    const { fit, heights } = settle(tall);
    expect(fit).toMatchObject({ height: null, follows: true });
    expect(heights).toHaveLength(3);
    // Nothing the page reports after moves it.
    expect(fitted(fit, { height: 3000, frame: 798 })).toBe(fit);
  });

  it("fits a page that grew for its own reasons as the frame was resized", () => {
    let { fit } = settle(() => 500);
    fit = fitted(fit, { height: 600, frame: 500 });
    expect(fit.height).toBe(602);
    // More is added just as the frame takes its new height.
    fit = fitted(fit, { height: 700, frame: 600 });
    expect(fit.height).toBe(502);
    fit = fitted(fit, { height: 700, frame: 500 });
    expect(fit).toMatchObject({ height: 702, follows: false });
    expect(settle(() => 700, fit).fit.height).toBe(702);
  });

  it("fits a page that keeps growing, however the resizes fall", () => {
    let height = 900;
    let fit = unfitted(null);
    for (let i = 0; i < 40; i++) {
      height += 20;
      fit = fitted(fit, { height, frame: (fit.height ?? PANE) - 2 });
      expect(fit.follows).toBe(false);
    }
    expect(settle(() => height, fit).fit.height).toBe(height + 2);
  });

  it("fits a page that rewraps shorter once its scrollbar is gone", () => {
    expect(settle((frame) => (frame < 1480 ? 1500 : 1480)).fit).toMatchObject({
      height: 1482,
      follows: false,
    });
  });

  it("is the pane's once a page that fitted is laid out by the viewport", () => {
    const { fit } = settle(() => 500);
    expect(settle((frame) => frame + 16, fit).fit.follows).toBe(true);
  });

  it("waits for a resize being undone to reach the page", () => {
    let fit = fitted(unfitted(null), { height: 1000, frame: 798 });
    fit = fitted(fit, { height: 1200, frame: 1000 });
    expect(fit.height).toBe(800);
    fit = fitted(fit, { height: 1190, frame: 1000 });
    expect(fit).toMatchObject({ height: 800, follows: false });
    expect(fitted(fit, { height: 1000, frame: 798 }).follows).toBe(true);
  });

  it("takes nothing from a frame that is not laid out", () => {
    const fit = unfitted(null);
    expect(fitted(fit, { height: 16, frame: 0 })).toBe(fit);
  });
});
