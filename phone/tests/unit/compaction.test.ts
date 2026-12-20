import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { clearOutboxes } from "../../src/outbox.svelte";
import { joinHistory, type ReadHistory } from "../../src/historyParts";
import { fakePhone } from "./fakePhone";
import { relayDone, relaySnapshot } from "../conversations";

const boundary = { at: 10000, event: { type: "compacted", reason: "asked", tokensBefore: 9000, tokensAfter: 1200 } } as const;
const compacted = (): ReadHistory => ({ cut: false, items: [...relayDone().items, boundary] });
const talks: Talk[] = [];
afterEach(async () => { for (const talk of talks.splice(0)) await talk.close(); clearOutboxes(); });
function setup() {
  const fake = fakePhone();
  fake.answerCall("integrated_history", relayDone);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_compact", () => null);
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  return { fake, talk };
}
const markers = (talk: Talk) => talk.conversation.entries.filter(e => e.kind === "compaction" && e.done && !e.failed);

test("completion of a requested compact refreshes the transcript boundary", async () => {
  const { fake, talk } = setup(); await talk.open();
  await talk.compact();
  fake.tellItem({ event: { id: "run-2", type: "compacting" } });
  fake.answerCall("integrated_history", compacted);
  fake.tellItem({ event: { id: "run-2", type: "state", state: "idle" } });
  await vi.waitFor(() => expect(markers(talk)).toHaveLength(1));
  expect(markers(talk)[0]).toMatchObject({ tokensBefore: 9000, tokensAfter: 1200 });
});

test("joining earlier pages keeps the boundary once and keeps preceding items above it", () => {
  const read = compacted();
  const n = read.items.length;
  const page = (start: number, end: number): ReadHistory => ({ items: read.items.slice(start, end), cut: start > 0,
    part: { ids: read.items.slice(start,end).map((_,i) => `i${start+i}`), before: start > 0, after: end < n, shortened: false, missing: false } });
  const joined = joinHistory(page(n-1,n), page(0,n), "before");
  expect(joined.items).toEqual(read.items);
  expect(joined.items.at(-1)?.event.type).toBe("compacted");
});

test("a transcript read still being written does not erase the live boundary", async () => {
  const { fake, talk } = setup(); await talk.open();
  fake.tellItem({ event: { ...boundary.event, id: "run-2" } });
  await vi.waitFor(() => expect(fake.calls.filter(c => c.method === "integrated_history").length).toBeGreaterThan(1));
  await vi.waitFor(() => expect(talk.catchingUp).toBe(false));
  expect(markers(talk)).toHaveLength(1);
});

