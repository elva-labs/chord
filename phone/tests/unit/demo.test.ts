import { resetRoute } from "../../src/route.svelte";
import { readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import * as ts from "typescript/ast";
import { parseTypeScript } from "../../../scripts/parse-typescript.mjs";
import type { IntegratedHistory, IntegratedSnapshot } from "../../src/core";
import { demoPhone } from "../../src/demo/phone";
import { firstReply, nextReply } from "../../src/demo/sample";
import { startDemo, endDemo, followPairing, pairing, cancelPairing } from "../../src/pairing.svelte";
import { fakePhone } from "./fakePhone";
import { following, putAway, setGroup, setOrder, view } from "../../src/sessions.svelte";

it("the demo imports only types and its own modules", () => {
  const root = resolve(import.meta.dirname, "../../src/demo");
  for (const file of readdirSync(root, { recursive: true, encoding: "utf8" })) {
    if (!/\.(ts|svelte)$/.test(file)) continue;
    const source = readFileSync(join(root, file), "utf8");
    expect(source).not.toMatch(/\b(invoke|listen|fetch|localStorage|sessionStorage|ChordSystem|require)\b|\b(import\s*\()/);
    const scripts = file.endsWith(".svelte") ? [...source.matchAll(/<script[^>]*>([\s\S]*?)<\/script>/g)].map(m => m[1]) : [source];
    for (const script of scripts) {
      for (const node of parseTypeScript(file, script).statements) {
        if (ts.isImportDeclaration(node) && node.importClause?.phaseModifier === ts.SyntaxKind.TypeKeyword) continue;
        if (ts.isExportDeclaration(node) && node.isTypeOnly) continue;
        if (!(ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) || !node.moduleSpecifier) continue;
        const path = node.moduleSpecifier;
        expect(ts.isStringLiteral(path) && /^\.\/[\w.-]+$/.test(path.text), file).toBe(true);
      }
    }
  }
});

describe("a sample computer", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  async function thread(phone: ReturnType<typeof demoPhone>, token: string) {
    const history = await phone.conversationCall<IntegratedHistory>("sample", token, "integrated_history");
    return history.items.flatMap(({ event }) => event.type === "text" ? [event.text] : []);
  }

  for (const [token, params, reply] of [
    ["theme", { answers: [["Warm grey"]] }, "Warm grey it is."],
    ["theme", { answers: [["Black"]] }, "Black it is."],
    ["theme", { answers: [["Blue"]] }, "Thanks, that settles it."],
    ["theme", { choice: "deny" }, "I went with warm grey"],
    ["packages", { choice: "allow" }, "All 42 tests pass"],
    ["packages", { choice: "allowSession" }, "All 42 tests pass"],
    ["packages", { choice: "deny" }, "Then I'll leave the tests to you."],
  ] as const) {
    it(`${token} answers ${JSON.stringify(params)} and leaves Needs you`, async () => {
      const phone = demoPhone();
      await phone.conversationCall("sample", token, "answers" in params ? "integrated_reply" : "integrated_answer", { request: token, ...params });
      vi.runAllTimers();
      expect((await thread(phone, token)).at(-1)).toContain(reply);
      expect((await phone.sessions()).sessions.find(row => row.token === token)?.waits).toBeNull();
      const fresh = demoPhone();
      const snapshot = await fresh.conversationCall<IntegratedSnapshot>("sample", token, "integrated_snapshot");
      expect(snapshot.requests).toHaveLength(1);
    });
  }

  it("replies once per message in all five sessions and keeps nothing on leaving", async () => {
    const phone = demoPhone();
    const rows = (await phone.sessions()).sessions;
    expect(rows).toHaveLength(5);
    for (const { token } of rows) {
      if (token === "theme" || token === "packages") {
        await phone.conversationCall("sample", token, "integrated_answer", { request: token, choice: "deny" });
        vi.runAllTimers();
      }
      await phone.conversationCall("sample", token, "integrated_send", { message: token, text: "Hello" });
      vi.runAllTimers();
      expect((await thread(phone, token)).at(-1)).toBe(token === rows[0].token ? firstReply : nextReply);
    }
    await phone.conversationCall("sample", "links", "integrated_send", { message: "pending", text: "More" });
    phone.dispose();
    expect(vi.getTimerCount()).toBe(0);
    expect(await thread(demoPhone(), "links")).not.toContain(nextReply);
  });
});

beforeEach(() => {
  resetRoute();
  history.replaceState({ depth: 0 }, "");
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
});
afterEach(() => { vi.restoreAllMocks(); });

it("keeps the sample list out of storage and restores the real view", async () => {
  const write = vi.spyOn(Storage.prototype, "setItem");
  view.order = "name";
  view.query = "other";
  startDemo();
  try {
    expect(view.order).toBe("used");
    following.list = await demoPhone().sessions();
    setGroup("project");
    setOrder("name");
    putAway({ device: "sample", closable: true, seen: null, text: "", tryNow: false });
    expect(view.putAway.sample).toBeDefined();
    expect(write).not.toHaveBeenCalled();
  } finally {
    endDemo();
    write.mockRestore();
  }
  expect(view).toMatchObject({ order: "name", query: "other", group: "needs", putAway: {} });
});

it("a skipped question stays skipped when the conversation opens again", async () => {
  vi.useFakeTimers();
  try {
    const phone = demoPhone();
    await phone.conversationCall("sample", "theme", "integrated_reply", { request: "theme", answers: null });
    vi.runAllTimers();
    await phone.conversationFollow("sample", "theme");
    const history = await phone.conversationCall<IntegratedHistory>("sample", "theme", "integrated_history");
    expect(history.items.map(item => item.event)).toContainEqual({
      type: "answered", request: "theme", answers: null, choice: "deny", message: null,
    });
    expect(history.items.at(-2)?.event).toMatchObject({ type: "text", text: expect.stringContaining("I went with warm grey") });
  } finally {
    vi.useRealTimers();
  }
});

it("a late pairing answer from the device cannot replace the sample", async () => {
  const device = fakePhone();
  const stop = followPairing(device.phone);
  try {
    startDemo();
    device.setPairing({ state: "unpaired", ended: null });
    expect(pairing.view.state).toBe("paired");
  } finally {
    stop();
    endDemo();
  }
});

describe("finishing sample work", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  for (const action of ["integrated_interrupt", "integrated_send"] as const) {
    it(`${action} closes the build before the turn ends`, async () => {
      const phone = demoPhone();
      await phone.conversationCall("sample", "start", action, { message: "next", text: "Thanks" });
      const { items } = await phone.conversationCall<IntegratedHistory>("sample", "start", "integrated_history");
      const at = items.findIndex(item => item.event.type === "turnEnded");
      expect(items[at - 1].event).toMatchObject({ type: "toolFinished", call: "build" });
      phone.dispose();
    });
  }

  for (const token of ["packages", "theme"]) {
    it(`delivers the complete ${token} outcome before a quick message`, async () => {
      const phone = demoPhone();
      const permission = token === "packages";
      await phone.conversationCall("sample", token, permission ? "integrated_answer" : "integrated_reply",
        { request: token, choice: "allow", answers: permission ? null : [["Black"]] });
      await phone.conversationCall("sample", token, "integrated_send", { message: "next", text: "Thanks" });
      vi.runAllTimers();
      const { items } = await phone.conversationCall<IntegratedHistory>("sample", token, "integrated_history");
      const events = items.map(item => item.event);
      const at = events.findIndex(e => e.type === "message" && e.message === "next");
      expect(events[at - 1].type).toBe("turnEnded");
      expect(events[at - 2]).toMatchObject({ type: "text", text: expect.stringContaining(permission ? "All 42 tests pass" : "Black it is") });
      if (permission) expect(events[at - 3]).toMatchObject({ type: "toolFinished", call: "tests" });
      expect(events.at(-2)).toMatchObject({ type: "text", text: firstReply });
    });
  }
});

it("a late pairing failure stays out of the demo and the next Welcome", async () => {
  const { phone } = fakePhone();
  phone.pairCancel = async () => { throw new Error("Old failure"); };
  const cancelling = cancelPairing(phone);
  startDemo();
  try {
    await cancelling;
    expect(pairing.said).toBeNull();
  } finally {
    endDemo();
  }
});
