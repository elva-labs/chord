import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { joinHistory, type ReadHistory } from "../../src/historyParts";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { fakePhone } from "./fakePhone";

function part(n: number, before = n > 0): ReadHistory {
  return { cut: before, items: [
    { at: n * 10, event: { type: "message", message: `m${n}`, state: "sent", error: null, text: `Question ${n}`, images: [] } },
    { at: n * 10 + 1, event: { type: "turnStarted", messages: [`m${n}`] } },
    { at: n * 10 + 2, event: { type: "text", block: `b${n}`, parent: null, text: `Answer ${n}`, done: true } },
    { at: n * 10 + 3, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } },
  ], part: { ids: [0,1,2,3].map(i => `${n}:${i}`), before, after: false, missing: false, shortened: false } };
}
const talks: Talk[] = [];
afterEach(() => { talks.splice(0).forEach(t => t.close()); clearOutboxes(); });
function setup() {
  const fake = fakePhone();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  return { fake, talk };
}
const questions = (talk: Talk) => talk.conversation.entries.filter(e => e.kind === "user").map(e => talk.conversation.messages[e.message].text);

test("tail, earlier turns and reconnect join once with the right cursors", async () => {
  const { fake, talk } = setup();
  fake.answerCall("integrated_history", ({ part: request }) => {
    const cursor = request as { before?: string; after?: string };
    if (cursor.before) { expect(cursor.before).toBe("2:0"); return part(1); }
    if (cursor.after) { expect(cursor.after).toBe("2:3"); return part(3); }
    return part(2);
  });
  await talk.open(); expect(questions(talk)).toEqual(["Question 2"]);
  await talk.earlier(); expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
  await talk.retry(); expect(questions(talk)).toEqual(["Question 1", "Question 2", "Question 3"]);
});

test("a drop in an earlier read retains both the thread and the cursor", async () => {
  const { fake, talk } = setup(); let dropped = true;
  fake.answerCall("integrated_history", ({ part: request }) => {
    if ((request as {before?: string}).before) { if (dropped) throw new Error("away"); return part(0); }
    return part(1);
  });
  await talk.open(); const shown = talk.conversation;
  await talk.earlier(); expect(talk.conversation).toBe(shown); expect(talk.hasEarlier).toBe(true);
  dropped = false;
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 3001);
  await talk.earlier();
  vi.restoreAllMocks(); expect(questions(talk)).toEqual(["Question 0", "Question 1"]);
});

test("a rewind or compaction that forgot the cursor replaces the thread", async () => {
  const { fake, talk } = setup(); let rewind = false;
  fake.answerCall("integrated_history", () => { const read = part(rewind ? 0 : 2); read.part!.missing = rewind; return read; });
  await talk.open(); rewind = true; await talk.retry();
  expect(questions(talk)).toEqual(["Question 0"]); expect(talk.hasEarlier).toBe(false);
});

test("an unread part requests delivery evidence without proving absence", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s");
  const { relaySnapshot } = await import("../conversations");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  await fake.phone.conversationFollow("m", "s");
  await outbox.send(fake.phone, "old", "Older than this part", [], 0);
  fake.answerCall("integrated_history", () => part(2)); await talk.open();
  expect(outbox.unsent[0]).toMatchObject({ state: "dropped", doubtful: true });
  expect(outbox.unsent[0].error).toContain("not known");
});

test("whole replies from an older desktop retain the whole-read behaviour", async () => {
  const { fake, talk } = setup(); const { part: _part, ...whole } = part(0);
  fake.answerCall("integrated_history", () => whole); await talk.open();
  expect(talk.hasEarlier).toBe(false); expect(questions(talk)).toEqual(["Question 0"]);
});

test("an overlapping in-progress turn replaces its suffix", () => {
  const kept = joinHistory(part(0), part(1), "after");
  const read = part(1); read.items[2] = { ...read.items[2], event: { type: "text", block: "b1", parent: null, text: "Updated", done: true } };
  expect(joinHistory(kept, read, "after").items).toHaveLength(8);
});

test("kept history opens offline without waiting for any machine call", async () => {
  const { fake, talk } = setup();
  fake.phone.historyCache = vi.fn(async () => part(1));
  fake.phone.conversationFollow = vi.fn(() => new Promise<number>(() => {}));
  void talk.open();
  await vi.waitFor(() => expect(talk.phase).toBe("open"));
  expect(questions(talk)).toEqual(["Question 1"]);
});

test("a complete part rereads a receipt taken between history and snapshot", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s");
  const { relaySnapshot } = await import("../conversations");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_send", () => null);
  await fake.phone.conversationFollow("m", "s"); await outbox.send(fake.phone, "old", "Was taken", [], 0);
  let reads = 0;
  fake.answerCall("integrated_history", () => {
    const read = part(0); reads++;
    if (reads > 1) {
      read.items[0].event = { type: "message", message: "old", text: "Was taken", images: [], state: "sent", error: null };
      read.items[1].event = { type: "turnStarted", messages: ["old"] };
    }
    return read;
  });
  await talk.open(); expect(reads).toBe(2); expect(outbox.unsent).toHaveLength(0);
});

test("an interrupted multi-part catch-up commits neither the new text nor its cursor", async () => {
  const { fake, talk } = setup(); let opening = true; let drop = true;
  const requested: unknown[] = [];
  fake.answerCall("integrated_history", ({ part: request }) => {
    if (opening) return part(2);
    requested.push(request);
    if ((request as {after?: string}).after === "2:3") { const read = part(3); read.part!.after = true; return read; }
    if (drop) throw new Error("away"); return part(4);
  });
  await talk.open(); opening = false; await talk.retry();
  expect(questions(talk)).toEqual(["Question 2"]);
  drop = false; await talk.retry();
  expect(requested[2]).toEqual({ after: "2:3" });
  expect(questions(talk)).toEqual(["Question 2", "Question 3", "Question 4"]);
});

test("a forgotten cursor with an empty tail clears rewound text", async () => {
  const { fake, talk } = setup(); fake.answerCall("integrated_history", () => part(2)); await talk.open();
  fake.answerCall("integrated_history", () => ({ items: [], cut: false, part: { ids: [], before: false, after: false, missing: true, shortened: false } }));
  await talk.retry(); expect(questions(talk)).toEqual([]);
});

test("a partial history cannot supply a whole-history duplicate-word count", async () => {
  const { fake, talk } = setup(); const { relaySnapshot } = await import("../conversations");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", () => part(2)); await talk.open(); await talk.send("Question 2");
  expect(outboxOf("m", "s").unsent[0].alike).toBe(-1);
});

test("live words read after the history survive a cold offline opening", async () => {
  const { fake, talk } = setup(); let saved: ReadHistory | null = null;
  fake.phone.historyCache = async (_, __, history) => { if (history) { saved = structuredClone(history); return null; } return saved; };
  fake.answerCall("integrated_history", () => part(0)); await talk.open();
  for (const { event } of part(1).items) fake.tellItem({ event: { ...event, id: "live-run" } });
  await vi.waitFor(() => expect(saved?.live).toHaveLength(4));
  talk.close(); fake.phone.conversationFollow = () => new Promise<number>(() => {});
  const reopened = new Talk(fake.phone, "m", "s"); talks.push(reopened); void reopened.open();
  await vi.waitFor(() => expect(reopened.phase).toBe("open"));
  expect(questions(reopened)).toEqual(["Question 0", "Question 1"]);
});

test("a cached conversation catches up through two switches with reused harness ids", async () => {
  const { fake, talk } = setup();
  function segment(scope: string, head: string, before: boolean, after: boolean): ReadHistory {
    const read = part(0, before);
    read.part = { ...read.part!, head, after, ids: read.items.map((_, i) => scope + i) };
    read.items.forEach((item, index) => {
      item.scope = scope;
      if (before && index === 0) item.wentOn = true;
      if (item.event.type === "message") item.event.text = scope;
      if (item.event.type === "text") item.event.text = "Answer " + scope;
    });
    return read;
  }
  fake.phone.historyCache = vi.fn(async () => segment("first", "first", false, false));
  const cursors: string[] = [];
  fake.answerCall("integrated_history", ({ part }) => {
    const { after } = part as { after: string };
    cursors.push(after);
    return after === "first3" ? segment("middle", "last", true, true) : segment("last", "last", true, false);
  });
  await talk.open();
  expect(cursors).toEqual(["first3", "middle3"]);
  expect(questions(talk)).toEqual(["first", "middle", "last"]);
  expect(talk.conversation.messages.m0.text).toBe("last");
  expect(talk.conversation.entries.filter(e => e.wentOn)).toHaveLength(2);
  expect(talk.conversation.entries.flatMap(e => e.kind === "agent" ? e.parts.flatMap(p => p.kind === "text" ? [p.text] : []) : []))
    .toEqual(["Answer first", "Answer middle", "Answer last"]);
});

function scoped(n: number, before = false) {
  const page = part(n, before);
  page.part!.head = String(n);
  for (const item of page.items) item.scope = String(n);
  return page;
}

test("late link keeps the old conversation visible until catch-up can cross it", async () => {
  const { fake, talk } = setup();
  fake.answerCall("integrated_history", () => scoped(0));
  await talk.open();
  const early = scoped(1);
  Object.assign(early.part!, { missing: true, unlinked: true });
  fake.answerCall("integrated_history", () => early);
  await talk.retry();
  expect(questions(talk)).toContain("Question 0");
  const linked = scoped(1, true);
  linked.items[0].wentOn = true;
  fake.answerCall("integrated_history", () => linked);
  await talk.retry();
  expect(questions(talk)).toEqual(["Question 0", "Question 1"]);
});

test("late link restores earlier messages on an empty catch-up after reopening", async () => {
  const { fake, talk } = setup();
  fake.phone.historyCache = vi.fn(async () => scoped(1));
  fake.answerCall("integrated_history", ({part: request}) => (request as {before?: string}).before ? scoped(0) :
    { items: [], cut: true, part: { head: "1", start: "1:0", ids: [], before: false, after: false, missing: false, shortened: false } });
  await talk.open();
  expect(talk.hasEarlier).toBe(true);
  await talk.earlier();
  expect(questions(talk)).toEqual(["Question 0", "Question 1"]);
  expect(talk.conversation.entries.filter(e => e.wentOn)).toHaveLength(1);
});

test.each(["failed", "interrupted"] as const)("reading earlier marks a %s fresh turn once", async outcome => {
  const { fake, talk } = setup();
  const page = scoped(1, true);
  page.items[0].wentOn = true;
  const end = page.items[3].event;
  if (end.type === "turnEnded") { end.outcome = outcome; end.error = "Stopped"; }
  fake.answerCall("integrated_history", ({part}) => (part as {before?: string}).before ? scoped(0) : page);
  await talk.open();
  await talk.earlier();
  expect(talk.conversation.entries.filter(e => e.wentOn).map(e => e.kind)).toEqual(["user"]);
});

test("a live briefing marks the message without waiting for another read", async () => {
  const { fake, talk } = setup();
  const { GOING_ON_HEAD, GOING_ON_END } = await import("$lib/instructions");
  fake.answerCall("integrated_history", () => scoped(0));
  await talk.open();
  fake.tellItem({event: { id: "fresh", type: "message", message: "next", state: "sent", text: [GOING_ON_HEAD, "Notes", GOING_ON_END, "", "Go on"].join("\n"), error: null, images: [] }});
  expect(talk.conversation.entries.find(e => e.kind === "user" && e.message === "next")?.wentOn).toBe(true);
});

test("duplicate words count only the current transcript", async () => {
  const { fake, talk } = setup();
  const { relaySnapshot } = await import("../conversations");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", ({part}) => (part as {before?:string}).before ? scoped(0) : scoped(1,true));
  await talk.open(); await talk.earlier(); await talk.send("Question 0");
  expect(outboxOf("m","s").unsent[0].alike).toBe(0);
});

test("a fresh run with no transcript yet marks where the previous history ends", async () => {
  const { fake, talk } = setup();
  const old = scoped(0);
  old.part!.head = "fresh";
  fake.answerCall("integrated_history", () => old);
  await talk.open();
  expect(talk.conversation.wentOn).toBe(true);
  expect(talk.conversation.began?.after).toBe(talk.conversation.entries.at(-1)?.key);
});

test("an empty catch-up fills a saved A to C gap in pages and keeps both cursors", async () => {
  const { fake, talk } = setup();
  const c = scoped(3, true);
  c.items[0].wentOn = true;
  c.part!.cursor = "tail";
  const cache = joinHistory(c, scoped(0), "before");
  fake.phone.historyCache = vi.fn(async () => cache);
  const calls: string[] = [];
  fake.answerCall("integrated_history", ({ part }) => {
    const { before, after } = part as { before?: string; after?: string };
    calls.push((before ?? after)!);
    if (!before) return { items: [], cut: true, part: { head: "3", chain: ["3", "b", "0"],
      ids: [], before: false, after: false, missing: false, shortened: false } };
    const b = scoped(before === "3:0" ? 2 : 1, true);
    for (const item of b.items) item.scope = "b";
    b.part!.start = "1:0";
    if (before === "2:0") b.items[0].wentOn = true;
    return b;
  });
  await talk.open();
  await vi.waitFor(() => expect(questions(talk)).toHaveLength(4));
  await talk.retry();
  expect(calls).toEqual(["tail", "3:0", "2:0", "tail"]);
  expect(questions(talk)).toEqual(["Question 0", "Question 1", "Question 2", "Question 3"]);
  expect(talk.conversation.entries.filter(e => e.wentOn)).toHaveLength(2);
  expect(talk.hasEarlier).toBe(false);
});

function gapSetup(beforePage: (cursor: string) => ReadHistory | Promise<ReadHistory>) {
  const { fake, talk } = setup();
  const saved = joinHistory(scoped(3, true), scoped(0), "before");
  fake.phone.historyCache = async () => saved;
  const calls: string[] = [];
  fake.answerCall("integrated_history", ({part}) => {
    const {before} = part as {before?: string};
    if (before) { calls.push(before); return beforePage(before); }
    const next = scoped(4);
    for (const item of next.items) item.scope = "3";
    next.part!.head = "3";
    next.part!.chain = ["3", "b", "0"];
    return next;
  });
  return { talk, calls, fake };
}
function middle(n: number) {
  const page = scoped(n, true);
  for (const item of page.items) item.scope = "b";
  page.part!.start = "1:0";
  return page;
}

test("a drop halfway through 31 pages keeps the new tail and resumes from the last page", async () => {
  let offline = true;
  const { talk, calls } = gapSetup(cursor => {
    const n = cursor === "3:0" ? 41 : Number(cursor.split(":")[0]) - 1;
    if (offline && n === 25) throw Error("offline");
    const page = middle(n);
    page.part!.start = "11:0";
    const answer = page.items[2].event;
    if (answer.type === "text") answer.text = "x".repeat(185000);
    return page;
  });
  const expected = (first: number) => [0, ...Array.from({ length: 42 - first }, (_, i) => first + i), 3, 4]
    .map(n => "Question " + n);
  await talk.open();
  await vi.waitFor(() => expect(calls).toHaveLength(17));
  expect(questions(talk)).toEqual(expected(26));
  expect(talk.catchingUp).toBe(false);
  offline = false;
  await talk.retry();
  await vi.waitFor(() => expect(questions(talk)).toEqual(expected(11)));
  expect(calls).toHaveLength(32);
  expect(calls.slice(16, 18)).toEqual(["26:0", "26:0"]);
});

test("close stops a pending fill without holding up new messages", async () => {
  let release!: (value: ReadHistory) => void;
  const pending = new Promise<ReadHistory>(resolve => release = resolve);
  const { talk, calls } = gapSetup(() => pending);
  const opening = talk.open();
  await vi.waitFor(() => expect(calls.length).toBe(1));
  const shown = questions(talk);
  await talk.close();
  release(middle(2));
  await opening;
  expect(shown).toContain("Question 4");
  expect(calls).toEqual(["3:0"]);
});

test("an obsolete boundary cannot block catch-up", async () => {
  const { talk } = gapSetup(() => { const p = scoped(0); p.part!.missing = true; return p; });
  await talk.open();
  expect(questions(talk)).toContain("Question 4");
  expect(talk.catchingUp).toBe(false);
});

test("a deleted middle is remembered across catch-ups", async () => {
  const { talk, calls } = gapSetup(() => scoped(0));
  await talk.open();
  await vi.waitFor(() => expect(calls.length).toBe(1));
  await talk.retry();
  expect(calls).toEqual(["3:0"]);
});

test("the fill stops retrying an unknown boundary", async () => {
  vi.useFakeTimers();
  try {
    const { talk, calls } = gapSetup(() => { const p = scoped(0); p.part!.missing = true; return p; });
    await talk.open();
    await vi.advanceTimersByTimeAsync(60000);
    expect(calls).toEqual(Array(4).fill("3:0"));
    expect(questions(talk)).toContain("Question 4");
    expect(talk.catchingUp).toBe(false);
  } finally { vi.useRealTimers(); }
});

test("a cache trimmed through the older side of a partial fill uses ordinary earlier paging", async () => {
  const { fake, talk, calls } = gapSetup(() => middle(2));
  const saved = joinHistory(scoped(3, true), middle(2), "before");
  saved.part!.partialBefore = "2:0";
  fake.phone.historyCache = async () => saved;
  await talk.open();
  await talk.retry();
  expect(talk.hasEarlier).toBe(true);
  expect(calls).toEqual([]);
});

test("the first half of a split turn precedes its agent reply", async () => {
  const { talk } = gapSetup(cursor => {
    const page = middle(1);
    const range = cursor === "3:0" ? [2] : [0, 2];
    page.items = page.items.slice(...range);
    page.part!.ids = page.part!.ids.slice(...range);
    return page;
  });
  await talk.open();
  await vi.waitFor(() => expect(questions(talk)).toContain("Question 1"));
  const words = talk.conversation.entries.flatMap(entry => {
    if (entry.kind === "user") return [talk.conversation.messages[entry.message].text];
    if (entry.kind === "agent") return entry.parts.flatMap(part => part.kind === "text" ? [part.text] : []);
    return [];
  });
  expect(words).toEqual([0, 1, 3, 4].flatMap(n => ["Question " + n, "Answer " + n]));
});
