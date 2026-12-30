import { beforeEach, describe, expect, it } from "vitest";
import { flushSync } from "svelte";
import type { SessionContinuation, SessionStoreData } from "$lib/core";
import { hiddenConversations, resetGoingOn, takeListedTranscripts, takeStoredContinuations, wholeLineageOf } from "$lib/goingOn.svelte";
import { emptySessionStore } from "$lib/sessionStore";
import { create, everyPast, reset, sessions, started, takeRemoteStarts } from "$lib/sessions.svelte";

const P = "/home/ada/dev/one";
const after = (from: string): SessionContinuation => ({ from, back: null, took: from });

/** A project whose conversations all have one token, listed oldest first. */
function list(ids: string[], links: Record<string, SessionContinuation>, more: Partial<SessionStoreData> = {}, listed = ids) {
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
  sessions.history[P] = listed.map((id) => ({ id, agent: "claude-code", account: null, title: id, modified: ids.indexOf(id) + 1, size: 1 }));
  takeListedTranscripts(P, listed, Object.fromEntries(listed.map((id) => [id, ids.indexOf(id) + 1])));
}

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
      resetGoingOn();
      list(ids, links, {}, listed);
      const visible = new Set(listed);
      const hidden = hiddenConversations(P, visible);
      const shown = listed.filter((id) => !hidden.has(id));
      const led = new Set(shown.flatMap((id) => wholeLineageOf(id, P)));
      expect(listed.filter((id) => !led.has(id)), JSON.stringify({ links, listed })).toEqual([]);
    }
  });
});
