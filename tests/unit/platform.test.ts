import { expect, it } from "vitest";
import { isWebKit } from "$lib/platform";

it("recognizes desktop WebKit even without Safari and excludes Chromium webviews", () => {
  expect(isWebKit({ userAgent: "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 (KHTML, like Gecko)" })).toBe(true);
  expect(isWebKit({ userAgent: "Mozilla/5.0 (X11; Linux) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15" })).toBe(true);
  const chrome = "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36";
  expect(isWebKit({ userAgent: chrome })).toBe(false);
  expect(isWebKit({ userAgent: chrome + " Edg/130.0.0.0" })).toBe(false);
  expect(isWebKit({})).toBe(false);
});
