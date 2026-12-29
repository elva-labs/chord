import { describe, expect, it } from "vitest";
import { ROW_MOTION, rowMove } from "$lib/motion";

const at = (left: number, top: number, width: number, height: number) => new DOMRect(left, top, width, height);

describe("how a row moves", () => {
  it("goes straight down from where it was, neither sideways nor stretched", () => {
    const move = rowMove(document.createElement("div"), { from: at(0, 10, 300, 40), to: at(10, 50, 298, 36) });
    expect(move.duration).toBe(ROW_MOTION);
    expect(move.css?.(0, 1)).toBe("transform: translateY(-40px)");
    expect(move.css?.(1, 0)).toBe("transform: translateY(0px)");
  });

  it("makes room at once for a row above that grew, and still closes a gap", () => {
    const node = document.createElement("div");
    expect(rowMove(node, { from: at(0, 10, 300, 40), to: at(0, 30, 300, 40) }, true).duration).toBe(0);
    expect(rowMove(node, { from: at(0, 30, 300, 40), to: at(0, 10, 300, 40) }, true).duration).toBe(ROW_MOTION);
  });

  it("stays still where only its width or inset changed", () => {
    const move = rowMove(document.createElement("div"), { from: at(0, 10, 300, 40), to: at(10, 10, 298, 36) });
    expect(move.duration).toBe(0);
  });
});
