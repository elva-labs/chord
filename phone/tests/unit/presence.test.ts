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
    expect(calls.at(-1)?.params).toEqual({ open: false });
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

it("renews immediately when native resume follows page visibility", async () => {
  const { phone, calls } = fakePhone();
  await phone.conversationFollow("desk", "t");
  let resume!: () => void;
  const remove = vi.fn();
  phone.onForeground = async heard => { resume = heard; return remove; };
  const prior = lock.state;
  lock.state = "open";
  const stop = followPresence(phone, "desk", "t", () => ({ finished: true, request: null }));
  try {
    flushSync();
    expect(calls).toHaveLength(1);
    resume();
    flushSync();
    expect(calls).toHaveLength(2);
    expect(calls.at(-1)?.params).toMatchObject({ open: true, finished: true });
  } finally {
    stop();
    lock.state = prior;
  }
  await Promise.resolve();
  expect(remove).toHaveBeenCalledOnce();
});

it("says that the user looks at a conversation whose computer is away, until they leave it", () => {
  const { phone } = fakePhone();
  const prior = lock.state;
  lock.state = "open";
  const call = vi.spyOn(phone, "conversationCall");
  const stop = followPresence(phone, "desk", "t", () => "front");
  try {
    flushSync();
    expect(call.mock.lastCall).toEqual(["desk", "t", "conversation_shown", { open: false, front: true }]);
  } finally {
    stop();
    lock.state = prior;
  }
  expect(call.mock.lastCall).toEqual(["desk", "t", "conversation_shown", { open: false }]);
});
