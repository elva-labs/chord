import { afterEach, expect, it, vi } from "vitest";
import type { ElsewhereSession } from "$lib/core";
import { cancelHold, holdSource, moveNow, releaseSource, sources } from "$lib/sourceHold.svelte";

vi.mock("$lib/openable", () => ({ openOnOf: () => ({ kind: "open", device: "source" }) }));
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
  hold.mockResolvedValue({ state: "held" });
  await holdSource(one, () => false);
  expect(hold.mock.calls[0][1].takesCommandResults).toBe(true);
  await vi.advanceTimersByTimeAsync(30_000);
  expect(hold.mock.calls[1][1]).toEqual({ token: one.token, claim: hold.mock.calls[0][1].claim, renew: true });
  await releaseSource(one.token, false);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(hold).toHaveBeenCalledTimes(2);
});

it("renews again after a renewal is lost", async () => {
  install();
  vi.useFakeTimers();
  hold.mockResolvedValueOnce({ state: "held" });
  await holdSource(one, () => false);
  hold.mockRejectedValueOnce(new Error("lost"));
  hold.mockResolvedValue({ state: "held" });
  await vi.advanceTimersByTimeAsync(30_000);
  await vi.advanceTimersByTimeAsync(5_000);
  await vi.advanceTimersByTimeAsync(30_000);
  expect(hold).toHaveBeenCalledTimes(4);
});

it.each(["waiting", "uploading"])("keeps polling after a lost answer while %s", async (state) => {
  install();
  hold.mockResolvedValueOnce({ state });
  hold.mockRejectedValueOnce(new Error("lost"));
  hold.mockResolvedValue({ state: "held" });
  expect(await holdSource(one, () => false)).toBe(hold.mock.calls[0][1].claim);
  expect(hold).toHaveBeenCalledTimes(3);
});

it("says why the source did not hold the session", async () => {
  install();
  hold.mockRejectedValue(new Error("A queued command needs to finish."));
  await expect(holdSource(one, () => false)).rejects.toThrow("A queued command");
  expect(hold).toHaveBeenCalledTimes(1);
});

function install() {
  vi.stubGlobal("__CHORD_CORE__", {
    relayOpen: async () => ({ host: "chord://source" }),
    sessionHold: hold,
  });
}

it("uses the same claim when Move now interrupts the source", async () => {
  install();
  hold.mockImplementation(async (_, request) => request.now ? { state: "held" } : { state: "waiting" });
  const result = holdSource(one, () => false);
  await vi.waitFor(() => expect(sources.session?.waiting).toBe(true));
  moveNow(one.token);
  expect(await result).toBe(hold.mock.calls[0][1].claim);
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

it("ends a failed upload with its reason after one upload", async () => {
  install();
  vi.useFakeTimers();
  hold.mockImplementation(async () => hold.mock.calls.length % 2
    ? { state: "uploading" }
    : { state: "failed", reason: "Account full" });
  const result = holdSource(one, () => false).catch(error => error.message);
  await vi.advanceTimersByTimeAsync(500);
  expect(await result).toBe("Account full");
  expect(hold).toHaveBeenCalledTimes(2);
});

it("bounds alternating uploads and errors from an older source", async () => {
  install();
  vi.useFakeTimers();
  hold.mockImplementation(async () => {
    if (hold.mock.calls.length % 2) return { state: "uploading" };
    throw new Error("Account full");
  });
  const result = holdSource(one, () => hold.mock.calls.length >= 12).catch(error => error.message);
  await vi.advanceTimersByTimeAsync(6000);
  expect(await result).toBe("Account full");
});

it.each(["waiting", "uploading"])("waits through scattered lost polls while %s on a source reporting failures", async (state) => {
  install();
  vi.useFakeTimers();
  hold.mockImplementation(async () => {
    const poll = hold.mock.calls.length;
    if (poll > 12) return { state: "held" };
    if (poll % 2 === 0) throw new Error("lost");
    return { state, reportsFailure: true };
  });
  const result = holdSource(one, () => false).catch(() => null);
  await vi.advanceTimersByTimeAsync(6000);
  expect(await result).toBe(hold.mock.calls[0][1].claim);
});
