import { flushSync } from "svelte";
import { expect, it, vi } from "vitest";
import { followPresence } from "../../src/presence.svelte";
import { lock } from "../../src/gate.svelte";
import { fakePhone } from "./fakePhone";

it("renews the visible conversation, pauses after idle and closes on leaving", async () => {
  const { phone, calls } = fakePhone();
  await phone.conversationFollow("desk", "t");
  const prior = lock.state;
  lock.state = "open";
  vi.useFakeTimers();
  const stop = followPresence(phone, "desk", "t", () => ({ finished: false, request: "one" }));
  try {
    flushSync();
    expect(calls.at(-1)?.params).toEqual({ open: true, active: true, finished: false, request: "one" });
    vi.advanceTimersByTime(10_000);
    flushSync();
    expect(calls).toHaveLength(2);
    vi.advanceTimersByTime(170_000);
    flushSync();
    expect(calls.at(-1)?.params.active).toBe(false);
    window.dispatchEvent(new Event("pointerdown"));
    flushSync();
    expect(calls.at(-1)?.params.active).toBe(true);
  } finally {
    stop();
    vi.useRealTimers();
    lock.state = prior;
  }
  expect(calls.at(-1)?.params).toEqual({ open: false });
});
