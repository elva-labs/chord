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

function turns(start: number, end: number, scope: string): ReadHistory {
  const pages = Array.from({ length: end - start }, (_, i) => part(start + i));
  const items = pages.flatMap(page => page.items.map(item => ({ ...item, scope })));
  const ids = pages.flatMap(page => page.part!.ids);
  return { items, cut: start > 0, part: { head: "d", ids, keys: ids, edges: ids.map(id => id.endsWith(":0")),
    before: start > 0, after: false, missing: false, shortened: false } };
}

function repaired(deleted = false) {
  const { fake, talk } = setup();
  let saved = joinHistory(turns(48, 64, "d"), turns(0, 16, "a"), "before");
  fake.phone.historyCache = async (_, __, history) => {
    if (history) saved = structuredClone(history);
    return saved;
  };
  const requests: string[] = [];
  fake.answerCall("integrated_history", ({ part }) => {
    const { before, after } = part as { before?: string; after?: string };
    requests.push((before ?? after)!);
    if (!before) {
      const delta = turns(64, 65, "d");
      delta.part!.chain = ["d", "c", "b", "a"];
      return delta;
    }
    if (deleted) {
      const page = turns(0, 16, "a");
      page.part!.chain = ["d", "c", "b", "a"];
      return page;
    }
    const end = Number(before.split(":")[0]);
    const page = turns(end - 8, end, end > 32 ? "c" : end > 16 ? "b" : "a");
    // The first page of C starts inside the oldest turn on that page.
    if (end === 48 || end === 40) {
      const source = turns(32, 48, "c");
      const range = end === 48 ? [34] : [0, 34];
      page.items = source.items.slice(...range);
      for (const key of ["ids", "edges", "keys"] as const) {
        Object.assign(page.part!, { [key]: source.part![key]!.slice(...range) });
      }
    }
    return page;
  });
  return { fake, talk, requests, saved: () => saved };
}

test("a repaired A to D gap keeps the tail and pages C, B and A through a split reply", async () => {
  const { talk, requests, saved } = repaired();
  await talk.open();
  expect(requests).toEqual(["63:3"]);
  expect(talk.hasEarlier).toBe(true);
  expect(questions(talk)[0]).toBe("Question 48");
  for (let i = 0; i < 6; i++) await talk.earlier();
  expect(requests).toEqual(["63:3", "48:0", "40:2", "32:0", "24:0", "16:0", "8:0"]);
  expect(talk.hasEarlier).toBe(false);
  const words = talk.conversation.entries.flatMap(entry => {
    if (entry.kind === "user") return [talk.conversation.messages[entry.message].text];
    if (entry.kind === "agent") return entry.parts.flatMap(part => part.kind === "text" ? [part.text] : []);
    return [];
  });
  expect(words).toEqual(Array.from({ length: 65 }, (_, i) => ["Question " + i, "Answer " + i]).flat());
  await talk.close();
  expect(saved().part!.ids).toEqual(turns(0, 65, "d").part!.ids);
});

test("hiding saves just the newer side and ordinary paging works on return", async () => {
  const { talk, saved, requests } = repaired();
  const visibility = vi.spyOn(document, "visibilityState", "get");
  try {
    await talk.open();
    const paging = talk.earlier();
    visibility.mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    await paging;
    await talk.earlier();
    expect(requests).toEqual(["63:3", "48:0"]);
    expect(saved().part).toMatchObject(turns(48, 65, "d").part!);
    visibility.mockReturnValue("visible");
    document.dispatchEvent(new Event("visibilitychange"));
    await talk.retry();
    await talk.earlier();
    expect(requests.at(-1)).toBe("40:2");
    expect(questions(talk)[0]).toBe("Question 32");
  } finally { visibility.mockRestore(); }
});

test("paging across deleted transcripts remembers the crossing after reopening", async () => {
  const { fake, talk, requests } = repaired(true);
  await talk.open();
  expect(talk.hasEarlier).toBe(true);
  await talk.earlier();
  await talk.close();
  const again = new Talk(fake.phone, "m", "s");
  talks.push(again);
  await again.open();
  expect(questions(again)[0]).toBe("Question 0");
  expect(again.hasEarlier).toBe(false);
  expect(requests).toEqual(["63:3", "48:0", "64:3"]);
});

test("a first page across a deletion survives catch-up until the chain changes", async () => {
  const { fake, talk } = setup();
  let chain = ["d", "b", "a"];
  fake.answerCall("integrated_history", ({ part }) => {
    const { before, after } = part as { before?: string; after?: string };
    if (!before && !after) return turns(3, 4, "d");
    const page = before ? turns(0, 1, "a") : turns(4, 4, "d");
    page.part!.chain = chain;
    return page;
  });
  await talk.open();
  await talk.earlier();
  await talk.retry();
  expect(questions(talk)).toEqual(["Question 0", "Question 3"]);
  expect(talk.hasEarlier).toBe(false);
  chain = ["d", "c", "b", "a"];
  await talk.retry();
  expect(questions(talk)).toEqual(["Question 3"]);
  expect(talk.hasEarlier).toBe(true);
});

test("an unconfirmed crossing is retried at each catch-up until the transcript can be read", async () => {
  const { fake, talk } = setup();
  const tail = turns(2, 3, "d");
  tail.part!.chain = ["d", "b", "a"];
  fake.phone.historyCache = async () => tail;
  let available = false;
  fake.answerCall("integrated_history", ({ part }) => {
    if ((part as { before?: string }).before)
      return available ? turns(1, 2, "b") : turns(0, 1, "a");
    const delta = turns(3, 3, "d");
    delta.part!.chain = tail.part!.chain;
    return delta;
  });
  await talk.open();
  for (let i = 0; i < 2; i++) {
    await talk.earlier();
    expect(questions(talk)).toEqual(["Question 0", "Question 2"]);
    await talk.retry();
    expect(questions(talk)).toEqual(["Question 2"]);
    expect(talk.hasEarlier).toBe(true);
  }
  available = true;
  await talk.earlier();
  expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
});

test("a new read across a trimmed gap supersedes its saved confirmation", async () => {
  const { fake, talk } = setup();
  const tail = turns(2, 3, "d");
  Object.assign(tail.part!, { confirmedGaps: ["d/b/a"] });
  fake.phone.historyCache = async () => tail;
  fake.answerCall("integrated_history", ({ part }) => {
    if ((part as { before?: string }).before) return turns(0, 1, "a");
    const delta = turns(3, 3, "d");
    delta.part!.chain = ["d", "b", "a"];
    return delta;
  });
  await talk.open();
  await talk.earlier();
  await talk.retry();
  expect(questions(talk)).toEqual(["Question 2"]);
  expect(talk.hasEarlier).toBe(true);
});

test("a crossing saved without confirmation can be paged again after an upgrade", async () => {
  const { fake, talk } = setup();
  const saved = joinHistory(turns(2, 3, "d"), turns(0, 1, "a"), "before");
  Object.assign(saved.part!, { crossed: ["d/b/a"] });
  fake.phone.historyCache = async () => saved;
  fake.answerCall("integrated_history", ({ part }) => {
    if ((part as { before?: string }).before) return turns(1, 2, "b");
    const delta = turns(3, 3, "d");
    delta.part!.chain = ["d", "b", "a"];
    return delta;
  });
  await talk.open();
  expect(questions(talk)).toEqual(["Question 2"]);
  await talk.earlier();
  expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
});

test("an empty catch-up repairs a saved tail without its earlier flag", async () => {
  const { fake, talk } = setup();
  const saved = part(2, false);
  saved.cut = true;
  fake.phone.historyCache = async () => saved;
  fake.answerCall("integrated_history", ({ part: request }) => {
    if ((request as { before?: string }).before) return part(1);
    return { items: [], cut: true, part: { first: "0:0", ids: [], before: true, after: false, missing: false, shortened: false } };
  });
  await talk.open();
  expect(talk.hasEarlier).toBe(true);
  await talk.earlier();
  expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
});

test("a stale start and an empty catch-up cannot admit older media", async () => {
  const { fake, talk } = setup();
  const saved = part(2, false);
  saved.beginning = { cursor: "0:0", state: "start" };
  const old = { id: "old", at: 5, liveAt: 50, caption: null, files: [] };
  const recent = { ...old, id: "recent", at: 21 };
  saved.presentations = [old, recent];
  fake.phone.historyCache = async () => saved;
  const logged = vi.fn(async () => {});
  fake.phone.historyState = logged;
  fake.answerCall("integrated_history", ({ part: request }) => {
    const read = part(0);
    if (!(request as { before?: string }).before) {
      read.items = [];
      read.part!.ids = [];
    }
    return { ...read, presentations: saved.presentations };
  });
  await talk.open();
  expect(talk.beginning).toEqual({ state: "unknown", before: "2:0", from: 20 });
  talk.conversation.earlierMore = null;
  expect(talk.timed.map(row => row.id)).toEqual(["recent"]);
  await talk.earlier();
  expect(talk.timed.map(row => row.id)).toEqual(["old", "recent"]);
  expect(logged.mock.calls).toEqual([["cache", "unknown"], ["catchup", "unknown"], ["earlier", "start"]]);
});

test("an unreadable reset probe keeps the new turn pageable without older cards", async () => {
  const { fake, talk } = setup();
  fake.answerCall("integrated_history", () => part(1));
  await talk.open();
  const replacement = part(2, false);
  replacement.part!.missing = true;
  replacement.presentations = [{ id: "old", at: 11, caption: null, files: [] }];
  let offline = true;
  fake.answerCall("integrated_history", ({ part: request }) => {
    if (!(request as { before?: string }).before) return replacement;
    if (offline) throw new Error("Offline");
    return { ...part(1), presentations: replacement.presentations };
  });
  await talk.retry();
  expect(questions(talk)).toEqual(["Question 2"]);
  expect(talk.conversation.earlierMoreWhy).toBeTruthy();
  expect(talk.hasEarlier).toBe(true);
  expect(talk.timed).toHaveLength(0);
  offline = false;
  await talk.earlier();
  expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
  expect(talk.timed).toHaveLength(1);
});

test("a reconnect overtaking a scroll retries the earlier cursor without another scroll", async () => {
  const { fake, talk } = setup();
  let release!: () => void;
  let earlier = 0;
  fake.answerCall("integrated_history", ({ part: request }) => {
    const { before, after } = request as { before?: string; after?: string };
    if (!before) return after ? part(3) : part(2);
    if (++earlier === 1) return new Promise(resolve => { release = () => resolve(part(1)); });
    return part(1);
  });
  await talk.open();
  const scroll = talk.earlier();
  await talk.retry();
  expect(questions(talk)).toEqual(["Question 2", "Question 3"]);
  release();
  await scroll;
  expect(questions(talk)).toEqual(["Question 1", "Question 2", "Question 3"]);
  expect(talk.readingEarlier).toBe(false);
});

test("an earlier page arriving between two forward pages survives both", async () => {
  const { fake, talk } = setup();
  let giveEarlier!: () => void;
  let giveLast!: () => void;
  let ready!: () => void;
  const waiting = new Promise<void>(resolve => { ready = resolve; });
  let held = false;
  fake.answerCall("integrated_history", ({ part: request }) => {
    const { before, after } = request as { before?: string; after?: string };
    if (before) return new Promise(resolve => { giveEarlier = () => resolve(part(1)); });
    if (!after) return part(2);
    if (after === "2:3") {
      const next = part(3);
      next.part!.after = true;
      return next;
    }
    if (held) return part(4);
    held = true;
    return new Promise(resolve => { giveLast = () => resolve(part(4)); ready(); });
  });
  await talk.open();
  const scroll = talk.earlier();
  const refresh = talk.retry();
  await waiting;
  giveEarlier();
  await scroll;
  expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
  giveLast();
  await refresh;
  expect(questions(talk)).toEqual(["Question 1", "Question 2", "Question 3", "Question 4"]);
});
