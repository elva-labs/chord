import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

/**
 * The window's policy is `frame-src 'none'` and nothing else. A `srcdoc`
 * frame inherits it, so any `script-src` there, one Tauri adds with hashes
 * of the app's own scripts included, stops the scripts in every frame.
 * Tauri adds its sources only to a packaged build, which no browser test
 * loads.
 */
describe("window policy", () => {
  const { security } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")).app;

  it("lets a frame load only what the app serves for frames", () => {
    expect(security.csp).toEqual({ "frame-src": "chord-page: http://chord-page.localhost" });
  });

  it("is given to a packaged window as it is written", () => {
    expect(security.dangerousDisableAssetCspModification).toBe(true);
  });
});
