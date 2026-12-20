// Joined histories preserve delivery evidence and tools across page boundaries.
import { afterEach, expect, test } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { joinHistory, type ReadHistory } from "../../src/historyParts";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { relaySnapshot } from "../conversations";
import { fakePhone } from "./fakePhone";

type Items = ReadHistory["items"];
const turn = (n: number): Items => [
  { at: n * 10, event: { type: "message", message: `m${n}`, state: "sent", error: null, text: `Question ${n}`, images: [] } },
  { at: n * 10 + 1, event: { type: "turnStarted", messages: [`m${n}`] } },
  { at: n * 10 + 2, event: { type: "text", block: `b${n}`, parent: null, text: `Answer ${n}`, done: true } },
  { at: n * 10 + 3, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } },
];
/** The host's answer holding items from..to of `all`, as `window` in history_part.rs. */
const win = (all: Items, from: number, to: number, shortened = false): ReadHistory => ({
  items: all.slice(from, to), cut: from > 0 || shortened,
  part: { ids: all.slice(from, to).map((_, i) => `i${from + i}`), before: from > 0, after: to < all.length, missing: false, shortened },
});
const talks: Talk[] = [];
afterEach(() => { talks.splice(0).forEach((t) => t.close()); clearOutboxes(); });
function setup() {
  const fake = fakePhone();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  return { fake, talk };
}
const tools = (talk: Talk) => talk.conversation.entries.flatMap((e) => e.kind === "agent" ? e.parts.filter((p) => p.kind === "tool") : []);

test("whole_reconnect_preserves_start", async () => {
  const { fake, talk } = setup(); const all = turn(0);
  fake.answerCall("integrated_history", () => win(all, 0, 4));
  await talk.open();
  expect(talk.conversation.earlierCut).toBe(false);
  fake.answerCall("integrated_history", () => win(all, 4, 4)); // after the last: nothing new
  await talk.retry();
  expect(talk.conversation.earlierCut).toBe(false);
});

test("reading_to_start_clears_cut", async () => {
  const { fake, talk } = setup(); const all = [...turn(0), ...turn(1)];
  fake.answerCall("integrated_history", ({ part }) => (part as { before?: string }).before ? win(all, 0, 4) : win(all, 4, 8));
  await talk.open(); await talk.earlier();
  expect(talk.hasEarlier).toBe(false);
  expect(talk.conversation.earlierCut).toBe(false);
});

test("whole_history_proves_lost_delivery", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s"); let all = turn(0);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", () => win(all, 0, 4));
  await talk.open();
  fake.answerCall("integrated_history", () => win(all, 4, 4));
  await talk.retry();
  await talk.send("Do this too");
  const id = outbox.unsent[0].id;
  // Another turn is read while the message still waits, then the computer restarts.
  all = [...all, ...turn(1)];
  const receipt = { type: "message", message: id, state: "queued", error: null, text: "Do this too", images: [] };
  fake.answerCall("integrated_snapshot", () => ({ ...relaySnapshot(false), messages: [receipt] }) as never);
  fake.answerCall("integrated_history", () => win(all, 4, 8));
  await talk.retry();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  fake.answerCall("integrated_history", () => win(all, 8, 8));
  await talk.retry();
  expect(outbox.unsent.map((m) => [m.state, m.error])).toEqual([["dropped", "the agent did not take it"]]);
});

// The run took it just before the phone followed, so no event tells of it; the
// transcript says so a moment later than the run. The read that whole
// conversations get once more (talk.svelte.ts, "Taken between the two answers")
// is left out where earlier parts are unread.
test("taken_between_answers_is_read_again", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s"); let all = [...turn(0), ...turn(1)];
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", () => win(all, 4, 8)); // earlier parts unread
  await talk.open();
  await talk.send("Do this too");
  const id = outbox.unsent[0].id; let reads = 0;
  fake.answerCall("integrated_history", ({ part }) => {
    const { after } = part as { after?: string };
    const answer = win(all, Number(after!.slice(1)) + 1, all.length);
    // Right after the first answer the run takes it, and its receipt is gone.
    if (reads++ === 0) all = [...all,
      { at: 90, event: { type: "message", message: id, state: "sent", error: null, text: "Do this too", images: [] } },
      { at: 91, event: { type: "turnStarted", messages: [id] } }];
    return answer;
  });
  await talk.retry();
  expect(outbox.unsent.map((m) => [m.state, m.error, m.doubtful])).toEqual([]);
});

for (const left of [false, true]) test(`shortened_delivery_asks_again${left ? "_after_reopening" : ""}`, async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s"); let all = [...turn(0), ...turn(1)];
  fake.answerCall("integrated_snapshot", () => relaySnapshot(true));
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", () => win(all, 4, 8, true));
  await talk.open();
  await talk.send("Do this too");
  const id = outbox.unsent[0].id;
  all = [...all, ...turn(2)];
  fake.answerCall("integrated_snapshot", () => ({ ...relaySnapshot(true), messages: [{ type: "message", message: id, state: "queued", error: null, text: "Do this too", images: [] }] }) as never);
  fake.answerCall("integrated_history", () => win(all, 8, 12));
  if (!left) await talk.retry();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  let shown = talk;
  if (left) {
    talk.close();
    fake.answerCall("integrated_history", () => win(all, 8, 12, true));
    shown = new Talk(fake.phone, "m", "s"); talks.push(shown); await shown.open();
  }
  fake.answerCall("integrated_history", () => win(all, 12, 12));
  for (let n = 0; n < 5; n++) await shown.retry();
  expect(outbox.unsent[0].state).toBe("dropped");
});

test("split_tool_keeps_result", async () => {
  const { fake, talk } = setup();
  const all: Items = [
    { at: 1, event: { type: "message", message: "m", state: "sent", error: null, text: "Go", images: [] } },
    { at: 2, event: { type: "turnStarted", messages: ["m"] } },
    { at: 3, event: { type: "toolStarted", call: "c", parent: null, name: "Bash", kind: "command" } },
    { at: 4, event: { type: "toolInput", call: "c", parent: null, delta: null, input: { command: "ls" }, truncated: false } },
    { at: 5, event: { type: "toolFinished", call: "c", parent: null, output: "fine", error: false, truncated: false, changes: [] } },
    { at: 6, event: { type: "text", block: "b", parent: null, text: "Done", done: true } },
    { at: 7, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 5, usage: null } },
  ];
  fake.answerCall("integrated_history", ({ part }) => (part as { before?: string }).before ? win(all, 0, 4) : win(all, 4, 7));
  await talk.open();
  await talk.earlier();
  const agents = talk.conversation.entries.filter((e) => e.kind === "agent");

  expect(tools(talk).map((t) => t.kind === "tool" && [t.call, t.error, t.result])).toEqual([["c", false, "fine"]]);
});


test("subagent additions join once by opaque item key and advance the cursor", () => {
  const kept = win(turn(0), 0, 4);
  kept.part!.keys = ["a", "b", "c", "d"];
  const read = win([turn(1)[2], turn(0)[2]], 0, 2);
  read.part!.ids = ["new-proof", "changed-proof"];
  read.part!.keys = ["child", "c"];
  read.part!.cursor = "complete-prefix";
  read.part!.anchors = ["d", null];
  const joined = joinHistory(kept, read, "after");
  expect(joined.items).toHaveLength(5);
  expect(joined.part!.keys).toEqual(["a", "b", "c", "child", "d"]);
  expect(joined.part!.cursor).toBe("complete-prefix");
  expect(joinHistory(joined, read, "after").items).toHaveLength(5);
  const quiet = win([], 0, 0);
  expect(joinHistory(joined, quiet, "after").part!.cursor).toBe("complete-prefix");
});


test("earlier pages deduplicate child additions already read", () => {
  const kept = win(turn(1), 0, 4);
  kept.part!.keys = ["a", "b", "c", "d"];
  const read = win([turn(0)[0], turn(1)[0]], 0, 2);
  read.part!.keys = ["earlier", "a"];
  const joined = joinHistory(kept, read, "before");
  expect(joined.part!.keys).toEqual(["earlier", "a", "b", "c", "d"]);
  expect(joined.items).toHaveLength(5);
});
