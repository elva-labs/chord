import { expect, it, vi } from "vitest";
import type { SessionStoreHooks } from "$lib/sessionStore";
import type { SessionStoreData } from "$lib/core";
const captured = vi.hoisted(() => ({ hooks: null as SessionStoreHooks | null }));
vi.mock("$lib/sessionStore", async (original) => ({
  ...await original<typeof import("$lib/sessionStore")>(),
  configureSessionStore(hooks: SessionStoreHooks) { captured.hooks = hooks; },
}));
import { sessions, reset } from "$lib/sessions.svelte";
import { mergeHostInto } from "$lib/sessionStore";
import { sameValue } from "$lib/sessionStorage";

it.skipIf(!process.env.CHORD_SESSION_BENCH)("measures whole snapshot intake with synthetic sessions", () => {
  for (const count of [1500, 5000]) {
    reset();
    const data: SessionStoreData = { version: 1, mine: { "/scratch": [] }, names: {}, ownNames: [], placeholderNames: [], tokens: {} };
    for (let i = 0; i < count; i++) {
      const id = `session-${i}`;
      data.mine["/scratch"].push(id);
      data.names[id] = `Session ${i}`;
      data.tokens[id] = { token: `token-${i}`, project: "/scratch" };
    }
    captured.hooks!.apply(data);
    const text = JSON.stringify(data);
    const times: Record<string, number> = {};
    const measure = (name: string, run: () => void) => {
      const start = performance.now();
      for (let i = 0; i < 30; i++) run();
      times[name] = (performance.now() - start) / 30;
    };
    measure("parse", () => { JSON.parse(text); });
    measure("current", () => { captured.hooks!.current(); });
    measure("comparePlain", () => { sameValue(data, JSON.parse(text)); });
    const before = captured.hooks!.current();
    measure("apply", () => { captured.hooks!.apply(data, before); });
    measure("serializePlain", () => { JSON.stringify(data); });
    measure("serializeReactive", () => { JSON.stringify(sessions.tokens); });
    const hostIds = new Set(data.mine["/scratch"]);
    const hosts = new Map([[null, hostIds]]);
    measure("mergePlain", () => { mergeHostInto(data, null, data, hostIds, hosts); });
    let answer = 0;
    measure("answer", () => {
      const incoming = JSON.parse(text) as SessionStoreData;
      incoming.names["session-0"] = `Answer ${answer++}`;
      const current = captured.hooks!.current();
      const { next } = mergeHostInto(current, null, incoming, hostIds, hosts);
      captured.hooks!.apply(next, current);
    });
    process.stderr.write(JSON.stringify({ count, times }) + "\n");
    expect(sessions.names["session-0"]).toBe("Answer 29");
  }
  reset();
});

it("patches changed entries without replacing unrelated reactive objects", () => {
  reset();
  const initial: SessionStoreData = { version: 1, mine: { "/scratch": ["a", "b"] }, names: { a: "A", b: "B" }, ownNames: [], placeholderNames: [], tokens: { b: { token: "b-token", project: "/scratch" } } };
  captured.hooks!.apply(initial);
  const names = sessions.names, mine = sessions.mine, ids = sessions.mine["/scratch"], tokens = sessions.tokens, token = sessions.tokens.b;
  const before = captured.hooks!.current();
  const next = structuredClone(before);
  next.names.a = "Renamed";
  next.ownNames.push("a");
  captured.hooks!.apply(next, before);
  expect(sessions.names).toBe(names);
  expect(sessions.names.a).toBe("Renamed");
  expect(sessions.own.a).toBe(true);
  expect(sessions.mine).toBe(mine);
  expect(sessions.mine["/scratch"]).toBe(ids);
  expect(sessions.tokens).toBe(tokens);
  expect(sessions.tokens.b).toBe(token);
  const previous = captured.hooks!.current();
  delete next.names.a;
  next.ownNames = [];
  captured.hooks!.apply(next, previous);
  expect(sessions.names.a).toBeUndefined();
  expect(sessions.own.a).toBeUndefined();
  reset();
});

it("mirrors membership, token, flag and quarantine removals", () => {
  reset();
  const initial: SessionStoreData = {
    version: 1, mine: { "/scratch": ["a", "b"] }, names: { a: "A", b: "B" },
    ownNames: ["a"], placeholderNames: ["b"], quarantined: ["b"],
    tokens: { a: { token: "a-token", project: "/scratch" } },
  };
  captured.hooks!.apply(initial);
  captured.hooks!.flushMirror!();
  const before = captured.hooks!.current();
  const next = structuredClone(before);
  next.mine = { "/other": ["b"] };
  delete next.names.a;
  next.ownNames = [];
  next.placeholderNames = [];
  next.quarantined = [];
  next.tokens = { b: { token: "b-token", project: "/other", team: "team" } };
  captured.hooks!.apply(next, before);
  expect(captured.hooks!.current()).toEqual(next);
  expect(captured.hooks!.flushMirror!()).toBe(true);
  expect(JSON.parse(localStorage.getItem("chord.names")!)).toEqual({ b: "B" });
  expect(JSON.parse(localStorage.getItem("chord.mine")!)).toEqual({ "/other": ["b"] });
  reset();
});
