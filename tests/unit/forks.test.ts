import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  conversationOf,
  handleOf,
  launch,
  linkOf,
  listenIntegrated,
  resetIntegrated,
  send,
} from "$lib/integrated.svelte";
import { Conversation } from "$lib/conversation.svelte";
import { modelName } from "$lib/thread";
import { byKey, close, create, reopened, reset as resetSessions, sessions, wake } from "$lib/sessions.svelte";
import {
  canFork,
  canForkAt,
  dismissForkFailure,
  fork,
  forkAgain,
  forkFailureOf,
  forkFailureText,
  forkGlyphTitle,
  forkLinesOf,
  forkOffer,
  isFork,
  isForking,
  resetForks,
  unsaidForkOf,
} from "$lib/forks.svelte";
import { keepFork, startedForks, takeStoredForks } from "$lib/forkStore.svelte";
import { knowWorkflows } from "$lib/workflows.svelte";
import { choicesOf, openBack, pickBack, resetBack } from "$lib/rewind.svelte";
import { resetGoingOn } from "$lib/goingOn.svelte";
import { fakeIntegrated, type FakeIntegrated, type FakeIntegratedOptions } from "../fakeIntegrated";
import type { HarnessId, SessionFork } from "$lib/core";

const PROJECT = "/home/ada/dev/demo";
let fake: FakeIntegrated;
let stopListening = () => {};

async function install(options: FakeIntegratedOptions = {}) {
  fake = fakeIntegrated(options);
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    sessionLogin: async (_project: string, request: import("$lib/core").SessionLoginRequest) => ({ harness: request.harness, directory: request.directory ?? "", folder: request.directory ?? "", defaultFolder: "", account: request.account ?? null }),
    sessionLoginsCapture: async () => {},
    sessionStoreGet: async () => ({ stored: false, data: {} }),
    integratedStart: async (start: Parameters<FakeIntegrated["start"]>[0]) => fake.start(start),
    integratedSend: async (id: string, message: string, text: string, images?: never[]) =>
      fake.send(id, message, text, images),
    integratedSnapshot: async (id: string) => fake.snapshot(id),
    integratedHistory: async (options: Parameters<FakeIntegrated["history"]>[0]) => fake.history(options),
    integratedStop: async (id: string) => fake.stop(id),
    integratedRewindPoints: async (id: string) => fake.rewindPoints(id),
    integratedRewindPreview: async (id: string, message: string) => fake.rewindPreview(id, message),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) => fake.subscribe(handler),
    projectInfo: async (path: string) => ({ path, name: "demo", repository: path, isGit: true }),
    transcriptsMany: async (projects: string[]) => projects.map(() => []),
  };
  stopListening = await listenIntegrated();
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

async function started(agent: HarnessId = "claude-code") {
  const session = create(PROJECT, null, agent, null, null, null, null, undefined, "integrated");
  await launch(session.key);
  return session.key;
}

async function said(key: string, words: string): Promise<string> {
  const id = send(key, words)!;
  await settled();
  fake.turn(handleOf(key)!, "Done.");
  return id;
}

const kinds = (key: string) =>
  conversationOf(key).entries.map((entry) => (entry.kind === "user" ? `you:${conversationOf(key).messages[entry.message]?.text}` : entry.kind));

beforeEach(async () => {
  resetGoingOn();
  resetSessions();
  resetIntegrated();
  resetBack();
  resetForks();
  await install();
});

afterEach(() => {
  stopListening();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("the conversation store taking up a fork", () => {
  it("copies the thread as far as a message, or whole, and keeps the original as it was", () => {
    const from = new Conversation(() => 1_000);
    from.sessionId = "parent";
    for (const [id, words] of [
      ["m-1", "one"],
      ["m-2", "two"],
    ]) {
      from.apply({ type: "message", message: id, state: "sent", error: null, text: words, images: [] });
      from.apply({ type: "turnStarted", messages: [id] });
      from.apply({ type: "text", block: `b-${id}`, parent: null, text: `answer to ${words}`, done: true });
      from.apply({ type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1, usage: null });
    }
    const whole = new Conversation(() => 2_000);
    expect(whole.inherit(from, null)).toBe(from.entries.at(-1)!.key);
    expect(whole.entries.map((entry) => entry.kind)).toEqual(["user", "agent", "user", "agent"]);
    expect(whole.messages["m-2"].conversationId).toBe("parent");
    const cut = new Conversation(() => 2_000);
    expect(cut.inherit(from, "m-2")).toBe(from.entries[1].key);
    expect(cut.entries.map((entry) => entry.kind)).toEqual(["user", "agent"]);
    expect(cut.messages["m-2"]).toBeUndefined();
    expect(cut.order).toEqual(["m-1"]);
    // A turn of its own does not take an inherited turn's place.
    cut.apply({ type: "turnStarted", messages: [] });
    expect(Object.keys(cut.turns)).toHaveLength(2);
    expect(from.entries).toHaveLength(4);
  });

  it("names the original's models and shows its settings until the fork is ready", () => {
    const from = new Conversation(() => 1_000);
    from.ready = { models: [{ value: "claude-sonnet-5-5", name: "Sonnet" }] } as unknown as Conversation["ready"];
    from.settings = { model: "claude-sonnet-5-5", mode: null, effort: "high" };
    const fork = new Conversation(() => 2_000);
    fork.inherit(from, null);
    expect(modelName(fork, "claude-sonnet-5-5")).toBe("Sonnet");
    expect(fork.settings).toEqual(from.settings);
    expect(fork.ready).toBeNull();
  });
});

describe("forking from the window", () => {
  it("forks at the end into a new row on top, named as the original, and marks both threads", async () => {
    const key = await started();
    await said(key, "One.");
    await said(key, "Two.");
    expect(canFork(key)).toBe(true);
    const row = fork(key)!;
    expect(sessions.active).toBe(row.key);
    expect(isForking(row.key)).toBe(true);
    expect(isFork(row)).toBe(true);
    expect(kinds(row.key)).toEqual(["you:One.", "agent", "you:Two.", "agent"]);
    expect(forkLinesOf(row.key, () => {}).map((line) => line.text)).toEqual([
      expect.stringMatching(/^Forking from the end of “.+”$/),
    ]);
    await launch(row.key);
    expect(isForking(row.key)).toBe(false);
    const start = fake.calls.findLast((call) => call.method === "start");
    expect(start).toMatchObject({ options: { fork: { run: handleOf(key) } } });
    expect(handleOf(row.key)).not.toBeNull();
    expect(byKey(row.key)!.id).not.toBe(byKey(key)!.id);
    const lines = forkLinesOf(row.key, () => {});
    expect(lines).toHaveLength(1);
    expect(lines[0].text).toMatch(/^Forked from “.+”, .+\.$/);
    expect(lines[0].go?.label).toBe("Go to the original");
    expect(lines[0].after).toBe(conversationOf(row.key).entries.at(-1)!.key);
    const here = forkLinesOf(key, () => {});
    expect(here.map((line) => line.go?.label)).toEqual(["Go to the fork"]);
    expect(here[0].text).toMatch(/^Forked here, .+\.$/);
    let went: string | null = null;
    here[0].go!.to();
    lines[0].go!.to();
    forkLinesOf(key, (to) => (went = to))[0].go!.to();
    expect(went).toBe(row.key);
    expect(forkGlyphTitle(byKey(row.key)!)).toMatch(/^Forked from /);
    // The original is as it was.
    expect(kinds(key)).toEqual(["you:One.", "agent", "you:Two.", "agent"]);
  });

  it("forks from before a message, with that message in the new composer", async () => {
    const key = await started();
    const first = await said(key, "One.");
    const second = await said(key, "Two.");
    const said1 = conversationOf(key).messages[first];
    const said2 = conversationOf(key).messages[second];
    // Not before the first message, which would be a new conversation.
    expect(canForkAt(key, said1)).toBe(false);
    expect(canForkAt(key, said2)).toBe(true);
    const row = fork(key, second)!;
    expect(kinds(row.key)).toEqual(["you:One.", "agent"]);
    await launch(row.key);
    expect(fake.calls.findLast((call) => call.method === "start")).toMatchObject({
      options: { fork: { run: handleOf(key), message: second } },
    });
    expect(linkOf(row.key)!.draft).toBe("Two.");
    expect(forkLinesOf(row.key, () => {})[0].text).toMatch(/^Forked before “Two\.”, /);
    // The original's line stands before the message it was forked at.
    const here = forkLinesOf(key, () => {})[0];
    expect(here.after).toBe(conversationOf(key).entries[1].key);
  });

  it("offers a new session from here among the ways to go back", async () => {
    const key = await started();
    await said(key, "One.");
    const second = await said(key, "Two.");
    expect(await openBack(key, second, true)).toBe(true);
    const ways = choicesOf(key).map((choice) => choice.way);
    expect(ways).toEqual(["conversation", "fork"]);
    expect(await pickBack(key, 1)).toBeNull();
    expect(sessions.active).not.toBe(key);
    expect(isForking(sessions.active!)).toBe(true);
  });

  it("leaves no row where the harness refuses, says why on the original, and tries again", async () => {
    const key = await started();
    await said(key, "One.");
    fake.forkRefusal = "No message found with message.uuid of: x";
    const row = fork(key)!;
    const rows = sessions.all.length;
    await launch(row.key);
    expect(byKey(row.key)).toBeNull();
    expect(sessions.all.length).toBe(rows - 1);
    expect(sessions.active).toBe(key);
    expect(forkFailureOf(key)).toEqual({ why: "No message found with message.uuid of: x", message: null });
    expect(forkFailureText(key)).toBe(
      "No message found with message.uuid of: x. This conversation is as it was.",
    );
    fake.forkRefusal = null;
    const again = forkAgain(key)!;
    expect(forkFailureOf(key)).toBeNull();
    await launch(again.key);
    expect(byKey(again.key)!.status).toBe("running");
    fake.forkRefusal = "nope";
    const third = fork(key)!;
    await launch(third.key);
    dismissForkFailure(key);
    expect(forkFailureOf(key)).toBeNull();
  });

  it("is offered once something is said, in a fork once something is said in it", async () => {
    const key = await started();
    expect(forkOffer(key)).toMatchObject({ can: false, why: "Once something is said" });
    await said(key, "One.");
    const second = await said(key, "Two.");
    expect(canFork(key)).toBe(true);
    const row = fork(key)!;
    await launch(row.key);
    // The harness keeps nothing of the fork yet: its copied messages are
    // the original's, which it cannot go back to nor fork from.
    const copied = conversationOf(row.key).messages[second];
    expect(forkOffer(row.key)).toMatchObject({ can: false, why: "Once something is said" });
    expect(canForkAt(row.key, copied)).toBe(false);
    await said(row.key, "Three.");
    expect(canFork(row.key)).toBe(true);
    expect(canForkAt(row.key, conversationOf(row.key).messages[second])).toBe(true);
  });

  it("keeps a fork started here until the store holds it, or its row closes first", async () => {
    const key = await started();
    await said(key, "One.");
    const row = fork(key)!;
    await launch(row.key);
    // A snapshot before anything is said in the fork does not hold it.
    takeStoredForks(null, {});
    expect(isFork(byKey(row.key)!)).toBe(true);
    expect(forkLinesOf(key, () => {}).map((line) => line.text)).toEqual([expect.stringMatching(/^Forked here, /)]);
    close(row.key);
    expect(forkLinesOf(key, () => {})).toEqual([]);
  });

  it("starts a fork nothing was said in again as the fork it was after a restart, until the store holds it", async () => {
    const key = await started();
    await said(key, "One.");
    const second = await said(key, "Two.");
    const parent = byKey(key)!.id!;
    const row = fork(key, second)!;
    await launch(row.key);
    const id = byKey(row.key)!.id!;
    const unsaid = unsaidForkOf(row.key)!;
    expect(unsaid).toMatchObject({ from: parent, message: second });
    // The window starts again, as after a restart, with the fork's row
    // and where it was forked from on record; the core keeps the
    // original's transcript.
    stopListening();
    resetSessions();
    resetIntegrated();
    resetForks();
    stopListening = await listenIntegrated();
    const back = reopened(PROJECT, id, "claude-code", null, null, null, "integrated", null, false);
    keepFork(null, id, unsaid);
    knowWorkflows();
    wake(back.key);
    await launch(back.key);
    const start = fake.calls.findLast((call) => call.method === "start")!;
    expect(start.options).toMatchObject({ session: id, forked: unsaid });
    expect((start.options as { fork?: unknown }).fork).toBeUndefined();
    expect(byKey(back.key)!.id).toBe(id);
    expect(isFork(byKey(back.key)!)).toBe(true);
    // Its thread shows what it goes on from, as far as the message.
    await expect.poll(() => kinds(back.key)).toEqual(["you:One.", "agent"]);
    // Once something is said in it the store holds it, and it starts as
    // any other conversation.
    takeStoredForks(null, { [id]: unsaid });
    expect(unsaidForkOf(back.key)).toBeNull();
    expect(isFork(byKey(back.key)!)).toBe(true);
  });

  /** Starts the window again, as after a restart, with the fork's row
      and where it was forked from on record; the core keeps what it
      kept. Answers the fork's row, started. */
  async function restarted(id: string, unsaid: SessionFork, agent: HarnessId = "claude-code") {
    stopListening();
    resetSessions();
    resetIntegrated();
    resetForks();
    stopListening = await listenIntegrated();
    const back = reopened(PROJECT, id, agent, null, null, null, "integrated", null, false);
    keepFork(null, id, unsaid);
    knowWorkflows();
    wake(back.key);
    await launch(back.key);
    return back;
  }

  it("starts a fork from the end again as far as the original was when forked", async () => {
    const key = await started();
    await said(key, "One.");
    const row = fork(key, null)!;
    await launch(row.key);
    const id = byKey(row.key)!.id!;
    const unsaid = unsaidForkOf(row.key)!;
    expect(unsaid.entry).toBeDefined();
    // The original goes on after the fork was made.
    await new Promise((resolve) => setTimeout(resolve, 5));
    await said(key, "Two.");
    const back = await restarted(id, unsaid);
    expect(fake.calls.findLast((call) => call.method === "start")!.options).toMatchObject({ forked: unsaid });
    await expect.poll(() => kinds(back.key)).toEqual(["you:One.", "agent"]);
  });

  it("shows all the original says for a fork from the end its harness names no point for", async () => {
    const key = await started("antigravity");
    await said(key, "One.");
    const row = fork(key, null)!;
    await launch(row.key);
    const id = byKey(row.key)!.id!;
    const unsaid = unsaidForkOf(row.key)!;
    expect(unsaid.entry).toBeUndefined();
    await new Promise((resolve) => setTimeout(resolve, 5));
    await said(key, "Two.");
    // Antigravity CLI forks it again from the original's end as it is
    // now, which the thread shows whole.
    const back = await restarted(id, unsaid, "antigravity");
    await expect.poll(() => kinds(back.key)).toEqual(["you:One.", "agent", "you:Two.", "agent"]);
  });

  it("follows a fork started again under a new id, as an agent that makes its own names it", async () => {
    stopListening();
    await install({ mints: true });
    const key = await started();
    await said(key, "One.");
    const row = fork(key, null)!;
    await launch(row.key);
    const id = byKey(row.key)!.id!;
    const unsaid = unsaidForkOf(row.key)!;
    const back = await restarted(id, unsaid);
    expect(byKey(back.key)!.id).not.toBe(id);
    expect(unsaidForkOf(back.key)).toEqual(unsaid);
    expect(startedForks(null)?.has(id)).toBe(false);
    expect(isFork(byKey(back.key)!)).toBe(true);
  });

  it("goes on as a fresh conversation, and says why, where the fork cannot be made again", async () => {
    const key = await started();
    await said(key, "One.");
    const second = await said(key, "Two.");
    const row = fork(key, second)!;
    await launch(row.key);
    const id = byKey(row.key)!.id!;
    const unsaid = { ...unsaidForkOf(row.key)!, message: "gone" };
    const back = await restarted(id, unsaid);
    expect(fake.calls.findLast((call) => call.method === "start")!.options).toMatchObject({ forked: unsaid });
    expect(byKey(back.key)!.id).not.toBe(id);
    expect(byKey(back.key)!.resumedFrom).toBeNull();
    expect(unsaidForkOf(back.key)).toBeNull();
    expect(startedForks(null)?.has(id)).toBe(false);
    expect(isFork(byKey(back.key)!)).toBe(false);
    await settled();
    const entries = conversationOf(back.key).entries;
    expect(entries.map((entry) => entry.kind)).toEqual(["note"]);
    expect(entries[0]).toMatchObject({
      text: "This fork could not be made again: No message found with message.uuid of: gone. It goes on as a fresh conversation.",
    });
  });

  it("is offered at rest only, and greyed with the way to fork in a terminal", async () => {
    const key = await started();
    await said(key, "One.");
    send(key, "Two.");
    await settled();
    expect(forkOffer(key)).toMatchObject({ can: false, why: "Once the turn ends" });
    expect(fork(key)).toBeNull();
    fake.turn(handleOf(key)!, "Done.");
    expect(forkOffer(key)?.can).toBe(true);
    const terminal = create(PROJECT, null, "antigravity", null, null, null, null, undefined, "terminal");
    expect(forkOffer(terminal.key)).toMatchObject({ can: false, why: "Type /fork in its terminal" });
    const claude = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "terminal");
    expect(forkOffer(claude.key)).toMatchObject({ can: false, why: "Type /branch in its terminal" });
  });

  it("forks Antigravity only from the end", async () => {
    const agy = await started("antigravity");
    await said(agy, "One.");
    const second = await said(agy, "Two.");
    expect(canFork(agy)).toBe(true);
    expect(canForkAt(agy, conversationOf(agy).messages[second])).toBe(false);
    expect(fork(agy, second)).toBeNull();
  });

  it("forks Codex from a message, the fork's id its own", async () => {
    stopListening();
    await install({ mints: true });
    const codex = await started("codex");
    await said(codex, "One.");
    const two = await said(codex, "Two.");
    const row = fork(codex, two)!;
    await launch(row.key);
    expect(byKey(row.key)!.id).toMatch(/^agent-thread-/);
    expect(linkOf(row.key)!.draft).toBe("Two.");
  });

  it("draws the lines from the session store after a restart, by when the fork was made", async () => {
    const key = await started();
    await said(key, "One.");
    const parent = byKey(key)!.id!;
    const late = Date.now() + 60_000;
    takeStoredForks(null, { "the-fork": { from: parent, at: late } });
    const lines = forkLinesOf(key, () => {});
    expect(lines.map((line) => line.text)).toEqual([expect.stringMatching(/^Forked here, /)]);
    expect(lines[0].after).toBe(conversationOf(key).entries.at(-1)!.key);
    // The fork is not open nor among the past sessions: there is nowhere to go.
    expect(lines[0].go).toBeNull();
    takeStoredForks(null, {});
    expect(forkLinesOf(key, () => {})).toEqual([]);
  });
});
