import { afterEach, expect, it, vi } from "vitest";
import type { ElsewhereSession } from "$lib/core";
import { cancelHold, holdSource, moveNow, releaseSource, sources } from "$lib/sourceHold.svelte";

vi.mock("$lib/openOn.svelte", () => ({ openOnOf: () => ({ kind: "open", device: "source" }) }));
const one = { token: "session" } as ElsewhereSession;
const hold = vi.fn();
afterEach(async () => {
  await releaseSource(one.token, false);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  hold.mockReset();
});

it("renews only the original hold until the claim finishes", async () => {
  install();
  vi.useFakeTimers();
  hold.mockResolvedValue({ state: "held", transfer: {} });
  await holdSource(one, () => false);
  await vi.advanceTimersByTimeAsync(30_000);
  expect(hold.mock.calls[1][1]).toEqual({ token: one.token, claim: hold.mock.calls[0][1].claim, renew: true });
  await releaseSource(one.token, false);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(hold).toHaveBeenCalledTimes(2);
});

function install() {
  vi.stubGlobal("__CHORD_CORE__", {
    relayOpen: async () => ({ host: "chord://source" }),
    sessionHold: hold,
  });
}

it("uses the same claim when Move now interrupts the source", async () => {
  install();
  const ticket = { stream: "final" };
  hold.mockImplementation(async (_, request) => request.now ? { state: "held", transfer: ticket } : { state: "waiting" });
  const result = holdSource(one, () => false);
  await vi.waitFor(() => expect(sources.session?.waiting).toBe(true));
  moveNow(one.token);
  expect(await result).toEqual(ticket);
  expect(hold.mock.calls.at(-1)?.[1]).toMatchObject({ now: true, claim: hold.mock.calls[0][1].claim });
});

it("cancels the outstanding claim before the next poll", async () => {
  install();
  hold.mockResolvedValue({ state: "waiting" });
  const result = holdSource(one, () => false);
  await vi.waitFor(() => expect(sources.session?.waiting).toBe(true));
  cancelHold(one.token);
  await result;
  await releaseSource(one.token, true);
  expect(hold.mock.calls.at(-1)?.[1]).toMatchObject({ cancel: true, claim: hold.mock.calls[0][1].claim });
});
