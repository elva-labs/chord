import { beforeEach, describe, expect, it } from "vitest";
import { TEXT_SIZES, canStepText, loadTextSize, stepText, textSize } from "$lib/textSize.svelte";

const KEY = "chord.textSize";
const drawn = () => document.documentElement.style.getPropertyValue("--text-scale");

beforeEach(() => {
  localStorage.clear();
  loadTextSize();
});

describe("the text size of conversations", () => {
  it("steps through the sizes, stops at each end, and goes back to the usual one", () => {
    for (const next of [110, 125, 150, 175, 200, 200]) {
      stepText(1);
      expect(textSize.percent).toBe(next);
    }
    expect(canStepText(1)).toBe(false);
    expect(drawn()).toBe("2");
    for (let at = 0; at < TEXT_SIZES.length; at++) stepText(-1);
    expect(textSize.percent).toBe(90);
    expect(canStepText(-1)).toBe(false);
    stepText(0);
    expect(textSize.percent).toBe(100);
    expect(drawn()).toBe("");
  });

  it("is kept, and one that is no step is the usual one", () => {
    stepText(1);
    textSize.percent = 100;
    loadTextSize();
    expect(textSize.percent).toBe(110);
    for (const kept of ["", "0", "105", "large"]) {
      localStorage.setItem(KEY, kept);
      loadTextSize();
      expect(textSize.percent).toBe(100);
    }
  });

  it("follows another window", () => {
    localStorage.setItem(KEY, "150");
    window.dispatchEvent(new StorageEvent("storage", { key: KEY }));
    expect(textSize.percent).toBe(150);
    expect(drawn()).toBe("1.5");
  });
});
