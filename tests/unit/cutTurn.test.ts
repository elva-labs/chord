import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { GO_ON, goOnInTerminal, goOnWithTurn, resetCutTurns, turnDone, turnGoesOn, type Going } from "$lib/cutTurn.svelte";
import {
  conversationOf,
  endedAway,
  handleOf,
  interrupt,
  launch,
  listenIntegrated,
  resetIntegrated,
  resume,
  send,
} from "$lib/integrated.svelte";
import { senderOf } from "$lib/senders.svelte";
import { byKey, create, ended, launch as launchTerminal, reset as resetSessions, started } from "$lib/sessions.svelte";
import { reset as resetWorkflows } from "$lib/workflows.svelte";
import { fakeIntegrated, type FakeIntegrated } from "../fakeIntegrated";

const PROJECT = "/home/ada/dev/demo";

let fake: FakeIntegrated;
let stopListening = () => {};
const spawned: { session?: string; prompt?: string | null }[] = [];

beforeEach(async () => {
  resetWorkflows();
  resetSessions();
  resetIntegrated();
  resetCutTurns();
  spawned.length = 0;
  fake = fakeIntegrated();
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    sessionLogin: async (_project: string, request: import("$lib/core").SessionLoginRequest) => ({ harness: request.harness, directory: request.directory ?? "", folder: request.directory ?? "", defaultFolder: "", account: request.account ?? null }),
    sessionLoginsCapture: async () => {},
    sessionStoreGet: async () => ({ stored: false, data: {} }),
    integratedStart: async (start: Parameters<FakeIntegrated["start"]>[0]) => fake.start(start),
    integratedSend: async (id: string, message: string, text: string, images?: never[], answering?: string[]) =>
      fake.send(id, message, text, images, answering),
    integratedInterrupt: async (id: string) => fake.interrupt(id),
    integratedSnapshot: async (id: string) => fake.snapshot(id),
    integratedHistory: async (options: Parameters<FakeIntegrated["history"]>[0]) => fake.history(options),
    integratedStop: async (id: string) => fake.stop(id),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) => fake.subscribe(handler),
    transcriptsMany: async (projects: string[]) => projects.map(() => []),
    spawn: async (options: { session?: string }) => {
      spawned.push(options);
      return { ptyId: `pty-${100 + spawned.length}`, sessionId: options.session ?? null };
    },
    kill: async () => {},
    resize: async () => {},
  };
  stopListening = await listenIntegrated();
});

afterEach(() => {
  resetCutTurns();
  stopListening();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

/** A conversation on a turn. */
async function atWork() {
  const row = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
  await launch(row.key);
  const id = handleOf(row.key)!;
  send(row.key, "Run the whole suite");
  await vi.waitFor(() => expect(said()).toHaveLength(1));
  fake.startTurn(id);
  return { key: row.key, id };
}

/** The process behind a conversation goes with its Chord, and the
    conversation is taken up again. */
function cut(key: string) {
  endedAway(key);
  return resume(key);
}

/** What was sent to the agents, in order. */
const said = () => fake.calls.flatMap((call) => (call.method === "send" ? [(call as unknown as { text: string }).text] : []));

/** The sends of Chord's own line to go on. */
const asked = () => said().filter((text) => text.includes(GO_ON)).length;

function hearing() {
  const heard: Going[] = [];
  return { heard, told: (going: Going) => void heard.push(going) };
}

describe("which turns go on by themselves", () => {
  it("is one the agent is at work on", async () => {
    const { key, id } = await atWork();
    expect(turnGoesOn(byKey(key)!)).toBe(true);
    expect(turnDone(byKey(key)!)).toBe(false);
    fake.endTurn(id);
    expect(turnGoesOn(byKey(key)!)).toBe(false);
    expect(turnDone(byKey(key)!)).toBe(true);
  });

  it("is not one that waits on the user", async () => {
    const { key, id } = await atWork();
    fake.ask(id, "Bash", { command: "npm test" });
    expect(turnGoesOn(byKey(key)!)).toBe(false);
  });

  it("is not one the user is stopping", async () => {
    const { key } = await atWork();
    void interrupt(key);
    expect(turnGoesOn(byKey(key)!)).toBe(false);
  });

  it("is told for a terminal by its agent being at work and asking nothing", () => {
    const row = create(PROJECT, "t-1");
    started(row.key, "pty-1", "t-1");
    expect(turnGoesOn(row)).toBe(false);
    row.working = true;
    expect(turnGoesOn(row)).toBe(true);
    row.needs = "permission";
    expect(turnGoesOn(row)).toBe(false);
  });
});

describe("a conversation going on with its turn", () => {
  it("is sent one message of Chord's once its run is up, and says it went on", async () => {
    const { key } = await atWork();
    const { heard, told } = hearing();
    const up = cut(key);
    goOnWithTurn(key, told);
    // Another restart before it is sent has it go on still.
    expect(turnGoesOn(byKey(key)!)).toBe(true);
    await up;
    await vi.waitFor(() => expect(asked()).toBe(1));
    expect(heard).toEqual([]);
    fake.startTurn(handleOf(key)!);
    await vi.waitFor(() => expect(heard).toEqual([{ on: true }]));
    const sent = Object.values(conversationOf(key).messages).find((message) => message.text.includes(GO_ON))!;
    expect(senderOf(sent)).not.toBeNull();
    // Once, however the turn and those after it end.
    fake.endTurn(handleOf(key)!);
    flushSync();
    send(key, "Thanks");
    await vi.waitFor(() => expect(said().at(-1)).toContain("Thanks"));
    fake.startTurn(handleOf(key)!);
    fake.endTurn(handleOf(key)!);
    flushSync();
    expect(asked()).toBe(1);
    expect(heard).toEqual([{ on: true }]);
  });

  it("leaves the turn to the user where they wrote first, once the session was up", async () => {
    const { key } = await atWork();
    const { heard, told } = hearing();
    const since = Date.now();
    await cut(key);
    send(key, "Leave the suite, fix the lint");
    goOnWithTurn(key, told, since);
    flushSync();
    await vi.waitFor(() => expect(said().at(-1)).toContain("fix the lint"));
    expect(asked()).toBe(0);
    expect(heard).toEqual([]);
  });

  it("is not held back by a message the cut left waiting", async () => {
    const { key } = await atWork();
    const { told } = hearing();
    await cut(key);
    const conversation = conversationOf(key);
    const left = Object.values(conversation.messages)[0];
    left.state = "sent";
    left.at = Date.now() - 60_000;
    goOnWithTurn(key, told);
    await vi.waitFor(() => expect(asked()).toBe(1));
  });

  it("says why where the session does not come up", async () => {
    const { key } = await atWork();
    const { heard, told } = hearing();
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.integratedStart = async () => {
      throw new Error("claude is not installed");
    };
    const up = cut(key);
    goOnWithTurn(key, told);
    await up;
    await vi.waitFor(() => expect(heard).toHaveLength(1));
    expect(heard[0]).toEqual({ on: false, why: expect.stringContaining("claude is not installed") });
    expect(asked()).toBe(0);
    expect(turnGoesOn(byKey(key)!)).toBe(false);
  });

  it("says why where the agent does not take the message", async () => {
    const { key } = await atWork();
    const { heard, told } = hearing();
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.integratedSend = async () => {
      throw new Error("the agent is gone");
    };
    const up = cut(key);
    goOnWithTurn(key, told);
    await up;
    await vi.waitFor(() => expect(heard).toEqual([{ on: false, why: expect.stringContaining("the agent is gone") }]));
  });
});

describe("a terminal going on with its turn", () => {
  it("starts again in its row on its conversation, with the line as its prompt", async () => {
    const row = create(PROJECT, "t-1");
    started(row.key, "pty-1", "t-1");
    row.working = true;
    ended({ id: "pty-1", code: null, clean: false });
    const { heard, told } = hearing();
    await goOnInTerminal(row.key, told);
    expect(byKey(row.key)!.status).toBe("starting");
    await launchTerminal(row.key, 80, 24, () => {});
    expect(spawned).toHaveLength(1);
    expect(JSON.stringify(spawned[0])).toContain("t-1");
    expect(spawned[0].prompt).toContain(GO_ON);
    expect(heard).toEqual([]);
    byKey(row.key)!.working = true;
    flushSync();
    expect(heard).toEqual([{ on: true }]);
  });

  it("does not say it went on where its process was started without the line", async () => {
    const row = create(PROJECT, "t-1");
    await launchTerminal(row.key, 80, 24, () => {});
    expect(byKey(row.key)!.status).toBe("running");
    const { heard, told } = hearing();
    goOnWithTurn(row.key, told);
    byKey(row.key)!.working = true;
    flushSync();
    expect(heard).toEqual([{ on: false, why: "The session had started before it was asked to." }]);
  });

  it("leaves one that still runs alone", async () => {
    const row = create(PROJECT, "t-1");
    started(row.key, "pty-1", "t-1");
    const { heard, told } = hearing();
    await goOnInTerminal(row.key, told);
    expect(byKey(row.key)!.status).toBe("running");
    expect(heard).toEqual([]);
  });
});
