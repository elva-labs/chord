import { afterEach, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { core } from "$lib/core";
import { beginWatch, stoppedApps, stoppedPage, watchFrame } from "$lib/pageWatch.svelte";

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("does not start a frame before Rust acknowledges it or after it was closed", async () => {
  vi.useFakeTimers();
  const ack = Promise.withResolvers<void>();
  const watch = vi.spyOn(core(), "pageWatch").mockReturnValueOnce(ack.promise);
  const beat = vi.spyOn(core(), "pageBeat");
  await beginWatch(() => "draft");
  const ready = vi.fn();
  const close = watchFrame({ page: "report" }, ready, vi.fn());
  expect(watch.mock.calls[0].slice(2)).toEqual([[JSON.stringify({ page: "report" })], "draft", "[]"]);
  expect(ready).not.toHaveBeenCalled();
  vi.advanceTimersByTime(500);
  expect(beat).toHaveBeenCalledOnce();
  close();
  ack.resolve();
  await ack.promise;
  expect(ready).not.toHaveBeenCalled();
  expect(watch.mock.lastCall?.slice(2)).toEqual([[], "", undefined]);
  vi.advanceTimersByTime(20000);
  expect(beat).toHaveBeenCalledOnce();
});

it("keeps all live frames stopped and binds recovered app handles to their session", async () => {
  const app = { owner: "one", token: "card", server: "demo" };
  vi.spyOn(core(), "pageRecovery").mockResolvedValue(["next", [
    [JSON.stringify({ page: "report" }), JSON.stringify(app)], "draft",
  ]]);
  expect(await beginWatch(() => "")).toBe("draft");
  expect(stoppedPage("report")).toBe(true);
  expect(stoppedPage("other")).toBe(false);
  expect(stoppedApps("one")).toEqual([app]);
  expect(stoppedApps("two")).toEqual([]);
});

it("keeps image bytes in Rust while the composer changes", async () => {
  const state = new SvelteMap([["text", ""], ["images", "large attachment"]]);
  const images = vi.fn(() => state.get("images")!);
  const watch = vi.spyOn(core(), "pageWatch");
  await beginWatch(() => state.get("text")!, images);
  const close = watchFrame({ page: "report" }, vi.fn(), vi.fn());
  try {
    flushSync();
    expect(watch.mock.lastCall?.[4]).toBe("large attachment");
    for (const text of ["a", "ab", "abc"]) {
      state.set("text", text);
      flushSync();
      expect(watch.mock.lastCall?.slice(3)).toEqual([text, undefined]);
    }
    expect(images).toHaveBeenCalledOnce();
    state.set("images", "[]");
    flushSync();
    expect(watch.mock.lastCall?.[4]).toBe("[]");
  } finally {
    close();
  }
});
