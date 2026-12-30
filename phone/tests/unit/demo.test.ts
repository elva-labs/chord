import { resetRoute } from "../../src/route.svelte";
import { readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import * as ts from "typescript/ast";
import { parseTypeScript } from "../../../scripts/parse-typescript.mjs";
import type { IntegratedHistory, IntegratedSnapshot } from "../../src/core";
import type { PhoneApprovals, PhoneCommandOffers, PhoneCommandState } from "../../src/phone";
import { demoPhone } from "../../src/demo/phone";
import { firstReply, nextReply, publish } from "../../src/demo/sample";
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

  it("replies once per message in every session and keeps nothing on leaving", async () => {
    const phone = demoPhone();
    const rows = (await phone.sessions()).sessions;
    expect(rows.filter(({ starter }) => !starter)).toHaveLength(6);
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

describe("the sample's offered command", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  const offers = (phone: ReturnType<typeof demoPhone>, token = "links") => phone.conversationCall<PhoneCommandOffers>("sample", token, "phone_command_offers");
  const asked = (phone: ReturnType<typeof demoPhone>, id: string) => phone.conversationCall<PhoneCommandState>("sample", "links", "phone_command_state", { id });
  const events = async (phone: ReturnType<typeof demoPhone>) =>
    (await phone.conversationCall<IntegratedHistory>("sample", "links", "integrated_history")).items.map(({ event }) => event);
  async function run(phone: ReturnType<typeof demoPhone>, id = "c1") {
    const { folder, offers: [{ offer }] } = await offers(phone);
    return phone.conversationCall<PhoneCommandState>("sample", "links", "phone_command_run", { id, offer, folder });
  }

  it("is in one session, as its text has it", async () => {
    const phone = demoPhone();
    const { offers: [offer] } = await offers(phone);
    expect(await events(phone)).toContainEqual(expect.objectContaining({ type: "text", block: offer.block, text: expect.stringContaining(`\`! ${offer.command}\``) }));
    expect((await offers(phone, "search")).offers).toEqual([]);
  });

  it("runs once for an id, prints and has the agent go on", async () => {
    const phone = demoPhone();
    expect(await asked(phone, "c1")).toEqual({ state: "notRun", reason: null });
    expect(await run(phone)).toMatchObject({ state: "running" });
    await run(phone);
    vi.runAllTimers();
    expect(await asked(phone, "c1")).toMatchObject({ state: "ended" });
    const all = await events(phone);
    expect(all.filter((event) => event.type === "command").map(({ state, output }) => [state, output])).toEqual([["running", null], ["done", publish.output.join("")]]);
    expect(all.slice(-2)).toMatchObject([{ type: "text", text: publish.reply }, { type: "turnEnded", outcome: "done" }]);
  });

  it("can be stopped, which the agent goes on from", async () => {
    const phone = demoPhone();
    await run(phone);
    vi.advanceTimersByTime(1000);
    await phone.conversationCall("sample", "links", "integrated_stop_command", { command: "c1" });
    vi.runAllTimers();
    const all = await events(phone);
    expect(all.findLast((event) => event.type === "command")).toMatchObject({ state: "stopped", output: publish.output[0] });
    expect(all.at(-2)).toMatchObject({ type: "text", text: publish.stopped });
  });

  it("ends behind the reply to a message sent meanwhile, and with the visit", async () => {
    const phone = demoPhone();
    await run(phone);
    vi.advanceTimersByTime(3000);
    await phone.conversationCall("sample", "links", "integrated_send", { message: "next", text: "Thanks" });
    vi.runAllTimers();
    expect((await events(phone)).flatMap((event) => event.type === "text" ? [event.text] : []).slice(-2)).toEqual([firstReply, publish.reply]);
    await run(phone, "c2");
    phone.dispose();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("the sample team's run", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  const read = (phone: ReturnType<typeof demoPhone>, token = "share") => phone.conversationCall<PhoneApprovals>("sample", token, "phone_approvals");
  const rowOf = async (phone: ReturnType<typeof demoPhone>, token = "share") => (await phone.sessions()).sessions.find((row) => row.token === token)!;
  const waiting = async (phone: ReturnType<typeof demoPhone>) => (await read(phone)).gates.find(({ atLimit }) => atLimit)!;
  const last = async (phone: ReturnType<typeof demoPhone>, token = "share") =>
    (await phone.conversationCall<IntegratedHistory>("sample", token, "integrated_history")).items.at(-1)!.event;

  it("has one approval that waits, on the lead alone", async () => {
    const phone = demoPhone();
    expect(await rowOf(phone)).toMatchObject({ waits: "permission", waitsFor: "Reviewer waits for you", teamRun: { agent: null, passed: 2, of: 3 } });
    expect(await rowOf(phone, "share-review")).toMatchObject({ waits: null, starter: "share", teamRun: { agent: "Reviewer" } });
    expect((await rowOf(phone, "search")).teamRun).toBeUndefined();
    await expect(read(phone, "search")).rejects.toThrow("no team");
  });

  it("another round sets the Reviewer to read, and its approval hands the change over", async () => {
    const phone = demoPhone();
    const { id: gate, seen } = await waiting(phone);
    // From a member's conversation as from the lead's.
    expect(await phone.conversationCall("sample", "share-review", "phone_approvals_allow_round", { gate, seen })).toMatchObject({ allowed: true, told: true, lead: "share" });
    expect(await rowOf(phone)).toMatchObject({ waits: null, running: true, teamRun: { step: "changeGates", waiting: [] } });
    expect(await rowOf(phone, "share-review")).toMatchObject({ running: true });
    await expect(phone.conversationCall("sample", "share", "phone_approvals_allow_round", { gate, seen })).rejects.toThrow("has changed");
    vi.runAllTimers();
    expect(await rowOf(phone)).toMatchObject({ running: false, teamRun: { step: "done", passed: 3, handedOver: { line: expect.any(String) } } });
    expect(await rowOf(phone, "share-review")).toMatchObject({ running: false });
    expect((await read(phone)).gates.at(-1)).toMatchObject({ standing: "approved", allowed: 1, verdict: { approved: true } });
    expect(await last(phone, "share-review")).toMatchObject({ type: "turnEnded", outcome: "done" });
  });

  it("a waiver needs a reason and is kept with the run", async () => {
    const phone = demoPhone();
    const { id: gate, seen } = await waiting(phone);
    await expect(phone.conversationCall("sample", "share", "phone_approvals_waive", { gate, seen, reason: " " })).rejects.toThrow("Say why");
    await phone.conversationCall("sample", "share", "phone_approvals_waive", { gate, seen, reason: " Good enough " });
    vi.runAllTimers();
    expect((await read(phone)).gates.at(-1)).toMatchObject({ standing: "waived", atLimit: false, waiver: { reason: "Good enough" } });
    expect((await rowOf(phone)).teamRun).toMatchObject({ step: "done", passed: 3 });
    expect((await rowOf(demoPhone())).waits).toBe("permission");
  });

  it("stopping the lead lets the Reviewer finish and hands nothing over", async () => {
    const phone = demoPhone();
    const { id: gate, seen } = await waiting(phone);
    await phone.conversationCall("sample", "share", "phone_approvals_allow_round", { gate, seen });
    await phone.conversationCall("sample", "share", "integrated_interrupt");
    expect(vi.getTimerCount()).toBe(0);
    expect(await rowOf(phone)).toMatchObject({ running: false, teamRun: { step: null, passed: 3, handedOver: null } });
    expect(await rowOf(phone, "share-review")).toMatchObject({ running: false });
    expect(await last(phone)).toMatchObject({ type: "turnEnded", outcome: "interrupted" });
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
