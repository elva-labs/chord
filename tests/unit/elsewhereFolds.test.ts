import {
  keptElsewhereFold,
  loadElsewhereFolds,
  resetElsewhereFolds,
  setElsewhereFold,
} from "$lib/elsewhereFolds.svelte";
import { beforeEach, describe, expect, it } from "vitest";

describe("the kept folds of other machines' sessions", () => {
  beforeEach(() => {
    localStorage.removeItem("chord.elsewhereFolds");
    resetElsewhereFolds();
  });

  it("keeps each project's choice across a restart", () => {
    setElsewhereFold("/a", false);
    setElsewhereFold("/b", true);
    resetElsewhereFolds();
    loadElsewhereFolds();
    expect(keptElsewhereFold("/a")).toBe(false);
    expect(keptElsewhereFold("/b")).toBe(true);
    expect(keptElsewhereFold("/c")).toBeUndefined();
  });

  it("reads what it cannot make sense of as no choice", () => {
    localStorage.setItem("chord.elsewhereFolds", JSON.stringify({ "/a": "no", "/b": false }));
    loadElsewhereFolds();
    expect(keptElsewhereFold("/a")).toBeUndefined();
    expect(keptElsewhereFold("/b")).toBe(false);
    localStorage.setItem("chord.elsewhereFolds", "{broken");
    loadElsewhereFolds();
    expect(keptElsewhereFold("/b")).toBeUndefined();
  });
});
