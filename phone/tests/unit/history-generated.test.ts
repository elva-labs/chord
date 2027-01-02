import { afterEach, expect, test, vi } from "vitest";
import { createRawSnippet } from "svelte";
import { placeResults } from "$lib/thread";
import type { Entry } from "$lib/conversation.svelte";
import type { ReadHistory } from "../../src/historyParts";
import { clearOutboxes } from "../../src/outbox.svelte";
import type { Presentation } from "../../src/presentations";
import { Talk } from "../../src/talk.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { fakePhone } from "./fakePhone";

type Item = ReadHistory["items"][number];
const render = createRawSnippet<[string]>(() => ({ render: () => "<span></span>" }));
const compact = { type: "compacted", reason: "full", tokensBefore: 8000, tokensAfter: 500 } as const;

function computer(random: (limit: number) => number) {
  const items: Item[] = [];
  const cards: Presentation[] = [];
  let scope = 0;
  function add(event: Item["event"]) {
    items.push({ event, scope: String(scope).padStart(64, "a"), at: 10000 + items.length * 100 });
  }
  function message(first = false) {
    const id = String(items.length);
    add({ type: "message", message: id, text: "Prompt " + id, state: first ? "sent" : "taken", error: null, images: [] });
    if (first) add({ type: "turnStarted", messages: [id] });
    add({ type: "text", text: "Answer " + id, block: "b" + id, done: true, parent: null });
    const call = "call" + id;
    const paired = random(2) === 0;
    if (paired) add({ type: "toolStarted", parent: null, call, name: "mcp__chord__present", kind: "mcp" });
    cards.push({ id, at: items.at(-1)!.at + 1, caption: "Chart " + id, call,
      files: [{ index: 0, name: "chart.md", size: 2, kind: "document" }] });
    if (paired) add({ type: "toolFinished", call, output: "", error: false, parent: null, changes: [], truncated: false });
  }
  function link() {
    if (items.length) add({ type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null });
    scope++;
    message(true);
  }
  for (let n = 0; n < 3; n++) {
    link();
    for (let i = 0; i < 7; i++) {
      if (i === 3) add(compact);
      message();
    }
  }
  return { items, cards, link, message, add };
}

type Model = ReturnType<typeof computer>;

// Use the records themselves as the oracle, independently of page and cache flags.
function check(talk: Talk, model: Model, first: number) {
  const c = talk.conversation;
  const entries = c.entries.filter(e => e.kind !== "agent" || e.parts.length);
  const words = entries.flatMap(e => {
    if (e.kind === "user") return [c.messages[e.message].text];
    if (e.kind === "compaction") return ["divider"];
    return e.kind === "agent" ? e.parts.flatMap(p => p.kind === "text" ? [p.text] : []) : [];
  });
  const expected = model.items.slice(first).flatMap(({ event: e }) =>
    e.type === "message" || e.type === "text" ? [e.text] : e.type === "compacted" ? ["divider"] : []);
  expect(words).toEqual(expected);
  const at = (e: Entry) => e.kind === "user" ? c.messages[e.message].at :
    e.kind === "agent" || e.kind === "compaction" ? e.at : null;
  const last = new Map(c.entries.flatMap(e => e.kind === "agent" ? [[e.turn, e.key] as const] : []));
  const placed = placeResults(entries, talk.timed.map(r => ({ ...r, render })), at,
    e => last.get(e.turn) === e.key ? c.turns[e.turn].endedAt : null);
  const shown = placed.rows.flatMap(row => {
    if (row.kind === "result") return [row.id];
    if (row.kind !== "agent") return [];
    const matched = row.parts.flatMap(p => p.kind === "tool" && talk.presented.has(p.call) ? [talk.presented.get(p.call)!] : []);
    return [...matched, ...(placed.within.get(row.key) ?? [])].sort((a, b) => a.at - b.at).map(r => r.id);
  });
  expect(shown).toEqual(model.cards.filter(r => r.at >= model.items[first].at).map(r => r.id));
  expect(talk.hasEarlier).toBe(first > 0);
}

function barrier() {
  let release!: () => void;
  const waiting = new Promise<void>(resolve => { release = resolve; });
  return { waiting, release };
}

async function exercise(seed: number) {
  let bits = seed;
  const random = (limit: number) => {
    bits ^= bits << 13; bits ^= bits >>> 17; bits ^= bits << 5;
    return (bits >>> 0) % limit;
  };
  const host = computer(random);
  const { items, cards } = host;
  const actions = ["plugin", "gap", "scroll", "reconnect", "lock", "restore", "compact", "append", "link", "reset", "unreadable", "scroll"];
  let reset = false, unreadable = false;
  let restart: number | undefined;
  function connection(token: string, saved?: ReadHistory, expectedFirst?: number) {
    const fake = fakePhone();
    let first = expectedFirst ?? (saved ? Number(saved.part!.ids[0]) : -1);
    fake.phone.historyCache = async (_, __, next) => {
      if (next) saved = structuredClone(next);
      return saved ? structuredClone(saved) : null;
    };
    fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
    let hold: ReturnType<typeof pause> | undefined;
    function pause() {
      const requested = barrier();
      const reply = barrier();
      return { requested, reply };
    }
    fake.answerCall("integrated_history", async ({ part }) => {
      if (hold) {
        const { requested, reply } = hold;
        hold = undefined;
        requested.release();
        await reply.waiting;
      }
      const { before, after } = part as { before?: string; after?: string };
      if (before && unreadable) throw new Error("Cannot read this part");
      const missing = reset && !!(before || after);
      reset = false;
      const forward = after !== undefined && !missing;
      const replacement = missing ? restart : undefined;
      restart = undefined;
      const width = 5 + random(15);
      let end = before && !missing ? Number(before) : items.length;
      let start = forward ? Number(after) + 1 : replacement ?? Math.max(0, end - width);
      if (forward) {
        end = Math.min(end, start + width);
        while (end > start && items[end - 1].scope !== items[start].scope) end--;
      } else {
        while (start < end && items[start].scope !== items[end - 1].scope) start++;
        // A reset on the same transcript must preserve the already seen prefix.
        first = first < 0 ? start : Math.min(first, start);
      }
      const chain = [...new Set(items.map(i => i.scope!))].reverse();
      const scope = items[start]?.scope ?? items.at(-1)!.scope;
      const origin = items.findIndex(i => i.scope === scope);
      const slice = items.slice(start, end);
      const more = slice.length > 0 && start > 0 && !(replacement !== undefined && seed % 2);
      return { items: slice, presentations: cards.slice(), cut: more,
        part: { head: chain[0], chain, ids: slice.map((_, n) => String(start + n)),
          ...(replacement !== undefined && !more ? {} : origin ? { start: String(origin) } : { first: "0" }),
          before: more, after: end < items.length, missing, shortened: false } };
    });
    const talk = new Talk(fake.phone, "m", token);
    return {
      fake, talk, check: () => check(talk, host, first), saved: () => structuredClone(saved!),
      pause: () => hold = pause(),
      snapshot() {
        const visible = { ...host, items: items.slice(), cards: cards.slice() };
        const start = first;
        return () => check(talk, visible, start);
      },
    };
  }
  let active = connection("active");
  try {
    await active.talk.open();
    while (true) {
      active.check();
      // Drain the pending sealed save and branch here. Scrolling the branch
      // must not change the initial position of the next random action.
      await vi.runOnlyPendingTimersAsync();
      const branch = connection("scroll", active.saved());
      try {
        await branch.talk.open();
        branch.check();
        let budget = items.length;
        while (branch.talk.hasEarlier && budget-- > 0) {
          await branch.talk.earlier();
          branch.check();
        }
        expect(branch.talk.beginning.state).toBe("start");
        check(branch.talk, host, 0);
      } finally { await branch.talk.close(); }
      if (!actions.length) break;
      const [action] = actions.splice(random(actions.length), 1);
      const { talk, fake } = active;
      switch (action) {
        case "scroll": await talk.earlier(); break;
        case "reset": reset = true; await talk.retry(); break;
        case "reconnect": await talk.retry(); break;
        case "append": {
          const start = items.length;
          host.message();
          for (const { event } of items.slice(start)) fake.tellItem({ event: { ...event, id: "run" } });
          fake.tellItem({ presentation: cards.at(-1)! });
          active.check();
          await talk.retry();
          break;
        }
        case "link": host.link(); await talk.retry(); break;
        case "plugin": {
          // A reply with a card, then a lock and a new turn in the same record.
          host.message();
          host.add({ type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null });
          await talk.retry();
          active.check();
          fake.tell({ state: "locked", ask: false });
          let previous = active.snapshot();
          const turn = items.length;
          host.message(true);
          const prompt = items[turn].event;
          if (prompt.type !== "message") throw new Error("Missing turn opener");
          prompt.sender = seed % 2 ? { kind: "plugin", name: "github" } : { kind: "chord" };
          // Either the opener was already visible or the whole turn was missed.
          if (seed % 2 === 0) {
            fake.tell({ state: "open", ask: false });
            await talk.retry();
            active.check();
            fake.tell({ state: "locked", ask: false });
            previous = active.snapshot();
            host.message();
          }
          previous();
          reset = true;
          restart = turn;
          const resetRead = active.pause();
          fake.tellItem({ again: "missed" }, true);
          fake.tell({ state: "open", ask: false });
          await resetRead.requested.waiting;
          previous();
          // Hold a disjoint replacement until its predecessor is checked.
          const probe = seed % 2 ? active.pause() : null;
          resetRead.reply.release();
          if (probe) {
            await probe.requested.waiting;
            previous();
            probe.reply.release();
          }
          await vi.advanceTimersByTimeAsync(0);
          expect(talk.caughtUp).toBe(true);
          active.check();

          // A quiet interval and a successful empty delta must not hide a
          // broken intermediate state behind the next changed cursor.
          const quiet = active.pause();
          const refresh = talk.retry();
          await quiet.requested.waiting;
          active.check();
          const cursor = talk.beginning.before;
          const scrolling = talk.earlier();
          active.check();
          const paging = cursor ? active.pause() : null;
          quiet.reply.release();
          await refresh;
          active.check();
          if (paging) {
            expect(talk.readingEarlier).toBe(true);
            await paging.requested.waiting;
            active.check();
            paging.reply.release();
          }
          await scrolling;
          if (cursor) expect(talk.beginning.before).not.toBe(cursor);
          active.check();
          host.message();
          restart = turn;
          reset = true;
          await talk.retry();
          break;
        }
        case "lock":
          fake.tell({ state: "locked", ask: false });
          host.message();
          fake.tellItem({ again: "missed" }, true);
          fake.tell({ state: "open", ask: false });
          await talk.retry();
          break;
        case "compact":
          fake.tellItem({ event: { id: "run", type: "compacting" } });
          host.add(compact);
          fake.tellItem({ event: { ...compact, id: "run" } });
          await vi.runOnlyPendingTimersAsync();
          break;
        case "gap": {
          // A repaired link reveals that the cached scopes skipped a record.
          await talk.close();
          const saved = active.saved();
          const start = items.findIndex(item => item.scope === items.at(-1)!.scope);
          const ids = [0, ...items.slice(start).map((_, i) => i + start)];
          saved.items = ids.map(i => items[i]);
          saved.part = { ...saved.part!, ids: ids.map(String), keys: undefined, before: false };
          active = connection("active", saved, start);
          await active.talk.open();
          break;
        }
        case "restore": {
          await talk.close();
          const saved = active.saved();
          const drop = random(saved.items.length);
          saved.items.splice(0, drop);
          saved.part!.ids.splice(0, drop);
          // Exercise a legacy trim as well as today's parallel-array trim.
          if (random(2)) saved.part!.keys?.splice(0, drop);
          saved.part!.before = false;
          active = connection("active", saved);
          await active.talk.open();
          break;
        }
        case "unreadable":
          unreadable = true;
          await talk.earlier();
          active.check();
          unreadable = false;
          vi.setSystemTime(Date.now() + 3001);
          await talk.earlier();
          break;
      }
    }
  } finally { await active.talk.close(); }
}

afterEach(() => { vi.useRealTimers(); clearOutboxes(); });

const extended = Number(import.meta.env.CHORD_HISTORY_SEEDS ?? 0);
for (const seed of [13, 409, 1170, 8051, ...Array.from({ length: extended }, (_, i) => 10001 + i)]) test("history event sequence " + seed, async () => {
  vi.useFakeTimers();
  await exercise(seed);
});
