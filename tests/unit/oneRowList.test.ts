import { beforeEach, describe, expect, it } from "vitest";
import { flushSync } from "svelte";
import type { SessionContinuation, SessionStoreData } from "$lib/core";
import { hiddenConversations, resetGoingOn, takeListedTranscripts, takeStoredContinuations, wholeLineageOf } from "$lib/goingOn.svelte";
import { emptySessionStore } from "$lib/sessionStore";
import { byKey, create, everyPast, reset, sessions, started, takeRemoteStarts } from "$lib/sessions.svelte";

const P = "/home/ada/dev/one";
const after = (from: string): SessionContinuation => ({ from, back: null, took: from });

/** A project whose conversations all have one token, listed oldest first. */
function list(ids: string[], links: Record<string, SessionContinuation>, more: Partial<SessionStoreData> = {}, listed = ids, times?: Record<string, { began: number; last: number }>) {
  const data: SessionStoreData = {
    ...emptySessionStore(),
    mine: { [P]: ids },
    tokens: Object.fromEntries(ids.map((id) => [id, { token: "one", project: P }])),
    continuations: links,
    ...more,
  };
  takeStoredContinuations(null, data);
  takeRemoteStarts(null, data);
  Object.assign(sessions.tokens, data.tokens);
  sessions.history[P] = listed.map((id) => ({ id, agent: "claude-code", account: null, title: id, modified: times?.[id].last ?? ids.indexOf(id) + 1, size: 1 }));
  takeListedTranscripts(P, listed, Object.fromEntries(listed.map((id) => [id, times?.[id].last ?? ids.indexOf(id) + 1])),
    times === undefined ? {} : Object.fromEntries(listed.map((id) => [id, times[id].began])));
}

/** A store in which the rows of `ids` were opened by hand. */
const byHand = (...ids: string[]): Partial<SessionStoreData> =>
  ({ desktop: { rows: { open: [] }, waiting: {}, detached: Object.fromEntries(ids.map((id) => [id, "one"])) } });

const rows = () => everyPast(P).map((entry) => entry.id);

beforeEach(() => {
  localStorage.clear();
  reset();
  resetGoingOn();
});

describe("a session in the list", () => {
  it("is one row where a link names the conversation before the one it went on from", () => {
    list(["a", "b", "c"], { b: after("a"), c: after("a") });
    expect(rows()).toEqual(["c"]);
    expect(wholeLineageOf("c", P)).toEqual(["a", "b", "c"]);
  });

  it("is one row where a link, or every link, is missing", () => {
    list(["a", "b", "c"], { b: after("a") });
    expect(rows()).toEqual(["c"]);
    list(["a", "b", "c"], {});
    expect(rows()).toEqual(["c"]);
    expect(wholeLineageOf("c", P)).toEqual(["a", "b", "c"]);
  });

  it("is one row where a transcript in the middle of its line has gone", () => {
    list(["a", "b", "c"], { b: after("a"), c: after("b") }, {}, ["a", "c"]);
    expect(rows()).toEqual(["c"]);
  });

  it("is one row while the conversation it has is open", () => {
    list(["a", "b"], {});
    const row = create(P, "b");
    started(row.key, "pty-1", "b");
    flushSync();
    expect(rows()).toEqual([]);
  });

  it("leaves the conversation before where the one after has no transcript", () => {
    list(["a", "b"], { b: after("a") }, {}, ["a"]);
    expect(rows()).toEqual(["a"]);
  });

  it("keeps a fork, one opened by hand and one the row left as rows of their own", () => {
    list(["a", "b"], {}, { forks: { b: { from: "a", at: 1 } } });
    expect(rows()).toEqual(["a", "b"]);
    list(["a", "b"], { b: after("a") }, { desktop: { rows: { open: [] }, waiting: {}, detached: { a: "one" } } });
    expect(rows()).toEqual(["a", "b"]);
    list(["a", "b"], { b: { from: null, back: null, took: "a" } }, { desktop: { rows: { open: [] }, waiting: {}, detached: {} } });
    expect(rows()).toEqual(["a", "b"]);
  });

  it("opened by hand is one row as it goes on, whatever the links in it say", () => {
    // Cleared in its terminal, which leaves no link.
    list(["a", "b", "c"], { b: after("a") }, byHand("a", "c"));
    expect(rows()).toEqual(["b", "c"]);
    expect(wholeLineageOf("c", P)).toEqual(["a", "c"]);
    // Gone on from its notes twice, the second link wrong and then missing.
    for (const wrong of [{ d: after("a") }, {}] as Record<string, SessionContinuation>[]) {
      list(["a", "b", "c", "d"], { b: after("a"), c: after("a"), ...wrong }, byHand("a", "c", "d"));
      expect(rows()).toEqual(["b", "d"]);
      expect(wholeLineageOf("d", P)).toEqual(["a", "c", "d"]);
      expect(wholeLineageOf("b", P)).toEqual(["a", "b"]);
    }
  });

  it("shows an earlier conversation opened by hand with nothing later than itself", () => {
    list(["a", "b"], {});
    expect(wholeLineageOf("a", P)).toEqual(["a"]);
    list(["a", "b", "c"], { b: after("a"), c: after("a") });
    expect(wholeLineageOf("b", P)).toEqual(["a", "b"]);
    expect(wholeLineageOf("a", P)).toEqual(["a"]);
  });

  it("folds one marked by an end without warning, which had no turn since the next began", () => {
    const inOrder = { a: { began: 1, last: 10 }, b: { began: 11, last: 20 }, c: { began: 21, last: 30 } };
    for (const links of [{}, { b: after("a"), c: after("a") }] as Record<string, SessionContinuation>[]) {
      list(["a", "b", "c"], links, byHand("b"), undefined, inOrder);
      expect(rows()).toEqual(["c"]);
      expect(wholeLineageOf("c", P)).toEqual(["a", "b", "c"]);
    }
  });

  it("keeps one opened by hand that had a turn since, or that is open", () => {
    list(["a", "b"], {}, byHand("a"), undefined, { a: { began: 1, last: 15 }, b: { began: 11, last: 20 } });
    expect(rows()).toEqual(["a", "b"]);
    const inOrder = { a: { began: 1, last: 10 }, b: { began: 11, last: 20 } };
    list(["a", "b"], {}, byHand("a"), undefined, inOrder);
    expect(rows()).toEqual(["b"]);
    const row = create(P, "a");
    started(row.key, "pty-1", "a");
    byKey(row.key)!.detached = true;
    flushSync();
    expect(rows()).toEqual(["b"]);
    expect(wholeLineageOf("b", P)).toEqual(["a", "b"]);
  });

  it("is not joined with one another session started, which the list leaves out", () => {
    list(["a", "b"], {}, { desktop: { rows: { open: [] }, waiting: {}, starters: { b: "lead" }, detached: {} } });
    expect(hiddenConversations(P, new Set(["a", "b"]))).toEqual(new Set());
    list(["a", "b"], {}, { desktop: { rows: { open: [] }, waiting: {}, starters: { a: "lead", b: "lead" }, detached: {} } });
    expect(hiddenConversations(P, new Set(["a", "b"]))).toEqual(new Set(["a"]));
  });

  it("is not joined with another session, nor under a token that cannot be trusted", () => {
    list(["a", "b"], {}, { tokens: { a: { token: "one", project: P }, b: { token: "two", project: P } } });
    expect(rows()).toEqual(["a", "b"]);
    list(["a", "b"], {}, { quarantined: ["a"] });
    expect(rows()).toEqual(["a", "b"]);
  });

  it("hides no conversation that a row does not lead to, however its links are", () => {
    const ids = ["a", "b", "c", "d"];
    // Each conversation's link in turn: none, plain to another, a going
    // back to another, or one left.
    const kinds = (id: string) => [
      undefined,
      ...ids.filter((other) => other !== id).flatMap((other) => [
        after(other),
        { from: null, back: other, took: other },
        { from: null, back: null, took: other },
      ]),
    ];
    let seed = 7;
    const pick = (most: number) => (seed = (seed * 48271) % 2147483647) % most;
    for (let round = 0; round < 1500; round += 1) {
      const links: Record<string, SessionContinuation> = {};
      for (const id of ids) {
        const all = kinds(id), link = all[pick(all.length)];
        if (link !== undefined) links[id] = link;
      }
      const listed = ids.filter(() => pick(5) > 0);
      const marked = round % 2 === 0 ? [] : ids.filter(() => pick(3) === 0);
      const times = round % 3 === 0 ? undefined : Object.fromEntries(ids.map((id) => { const began = pick(20); return [id, { began, last: began + pick(20) }]; }));
      resetGoingOn();
      list(ids, links, byHand(...marked), listed, times);
      const visible = new Set(listed);
      const hidden = hiddenConversations(P, visible);
      const shown = listed.filter((id) => !hidden.has(id));
      const led = new Set(shown.flatMap((id) => wholeLineageOf(id, P)));
      expect(listed.filter((id) => !led.has(id)), JSON.stringify({ links, listed, marked, times })).toEqual([]);
    }
  });
});
