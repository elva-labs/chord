import { flushSync } from "svelte";
import type { IntegratedEventBody, IntegratedHistory, IntegratedSnapshot } from "../../src/core";
import { closeTalk, NOT_RUNNING, onlyOnTheMachine, Talk, talkFor } from "../../src/talk.svelte";
import { fakePhone } from "./fakePhone";

const MACHINE = "studio";
const TOKEN = "tok-1";

function snapshot(over: Partial<IntegratedSnapshot> & { seq?: number } = {}): IntegratedSnapshot {
  return {
    state: "idle",
    turn: false,
    settings: { model: "opus", mode: null, effort: "high" },
    efforts: ["low", "high"],
    ready: null,
    requests: [],
    messages: [],
    limits: null,
    ...over,
  };
}

function said(message: string, text: string, state: "sent" | "queued" = "sent"): IntegratedEventBody {
  return { type: "message", message, state, error: null, text, images: [] };
}

function reply(block: string, text: string): IntegratedEventBody {
  return { type: "text", block, parent: null, text, done: true };
}

const HISTORY: IntegratedHistory = {
  items: [
    { at: 1_000, event: said("m1", "What is in the folder?") },
    { at: 1_001, event: { type: "turnStarted", messages: ["m1"] } },
    { at: 1_002, event: reply("b1", "Three files.") },
    {
      at: 1_003,
      event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 3, usage: null },
    },
  ],
  cut: false,
};

/** Every word of the thread, in order: the user's and the agent's, then
    the messages that stand under it. */
function words(talk: Talk): string[] {
  const conversation = talk.conversation;
  const thread = conversation.entries.flatMap((entry) => {
    if (entry.kind === "user") return [conversation.messages[entry.message]?.text ?? "?"];
    if (entry.kind === "agent") return entry.parts.flatMap((part) => (part.kind === "text" ? [part.text] : []));
    return [];
  });
  const below = conversation.below.flatMap((item) => (item.kind === "message" ? [item.message.text] : []));
  return [...thread, ...below];
}

async function settle() {
  for (let i = 0; i < 10; i += 1) await Promise.resolve();
  await new Promise((done) => setTimeout(done, 0));
  flushSync();
}

function machine(running: IntegratedSnapshot | null = snapshot()) {
  const fake = fakePhone();
  let run = running;
  fake.answerCall("integrated_snapshot", () => {
    if (run === null) throw { message: NOT_RUNNING };
    return run;
  });
  fake.answerCall("integrated_history", () => HISTORY);
  fake.answerCall("integrated_send", (params) => {
    if (run === null) throw { message: NOT_RUNNING };
    fake.tellItem({ event: { ...said(params.message as string, params.text as string), id: "run-2" } });
    return null;
  });
  fake.answerCall("sessions_held_resume", () => {
    run = snapshot();
    return { id: "run-2" };
  });
  return {
    ...fake,
    setRun(next: IntegratedSnapshot | null) {
      run = next;
    },
  };
}

afterEach(() => closeTalk());

test("opening follows the session first, then lays its history and its run", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  expect(fake.followed()).toEqual({ machine: MACHINE, token: TOKEN });
  expect(fake.calls.map((call) => call.method).sort()).toEqual(["integrated_history", "integrated_snapshot"]);
  expect(talk.phase).toBe("open");
  expect(words(talk)).toEqual(["What is in the folder?", "Three files."]);
  expect(talk.conversation.settings?.model).toBe("opus");
});

test("the events heard while it is read lie on either side of the snapshot by their place", async () => {
  const fake = machine(snapshot({ seq: 7 } as Partial<IntegratedSnapshot>));
  let release: () => void = () => {};
  fake.answerCall("integrated_history", () => new Promise((done) => (release = () => done(HISTORY))));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  const opening = talk.open();
  await settle();
  // Sent before the snapshot was taken: the snapshot holds it already.
  fake.tellItem({ event: { ...said("m2", "Before", "sent"), id: "run", seq: 7 } as never });
  // Sent after: played over the snapshot.
  fake.tellItem({ event: { ...said("m3", "After", "sent"), id: "run", seq: 8 } as never });
  release();
  await opening;
  expect(words(talk)).toEqual(["What is in the folder?", "Three files.", "Before", "After"]);
});

test("an item past a gap has the missed ones asked for and taken in order", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.tellItem({ event: { ...said("m2", "One"), id: "run" } }, true);
  fake.tellItem({ event: { ...said("m3", "Two"), id: "run" } });
  await settle();
  expect(fake.phone.conversationSince).toHaveBeenCalledWith(0);
  expect(words(talk).slice(-2)).toEqual(["One", "Two"]);
});

test("where the missed items are no longer kept, the conversation is read again", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.tellItem({ event: { ...said("m2", "Lost"), id: "run" } }, true);
  fake.forgetItems();
  fake.tellItem({ event: { ...said("m3", "After"), id: "run" } });
  await settle();
  expect(fake.phone.conversationFollow).toHaveBeenCalledTimes(2);
  expect(talk.phase).toBe("open");
});

test("an item saying to read again reads the conversation whole once", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.tellItem({ again: "missed" });
  fake.tellItem({ again: "run" });
  await settle();
  expect(fake.calls.filter((call) => call.method === "integrated_history")).toHaveLength(2);
  expect(words(talk)).toEqual(["What is in the folder?", "Three files."]);
});

test("a session with no process is started once when written to, and the message goes to its new run", async () => {
  const fake = machine(null);
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  expect(talk.phase).toBe("open");
  await Promise.all([talk.send("Go on"), talk.send("And this")]);
  await settle();
  const methods = fake.calls.map((call) => call.method);
  expect(methods.filter((method) => method === "sessions_held_resume")).toHaveLength(1);
  expect(words(talk).slice(-2)).toEqual(["Go on", "And this"]);
  expect(talk.starting).toBe(false);
});

test("a refused start leaves the message failed, to be sent again", async () => {
  const fake = machine(null);
  fake.answerCall("sessions_held_resume", () => {
    throw { message: "The machine is not reachable." };
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Go on");
  const [failed] = Object.values(talk.conversation.messages).filter((message) => message.text === "Go on");
  expect(failed?.error).toBe("The machine is not reachable.");
});

test("a turn is marked read once", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  talk.markRead(5);
  talk.markRead(5);
  talk.markRead(6);
  await settle();
  expect(fake.calls.filter((call) => call.method === "sessions_held_read").map((call) => call.params)).toEqual([
    { turn: 5 },
    { turn: 6 },
  ]);
});

test("a refused change of model leaves its reason", async () => {
  const fake = machine();
  fake.answerCall("integrated_configure", () => {
    throw { message: "That model is not offered." };
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.configure({ model: "nope" });
  expect(talk.configureError).toBe("That model is not offered.");
});

test("coming back to the same session catches up from where it was", async () => {
  const fake = machine();
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  fake.tellItem({ event: { ...said("m2", "While locked"), id: "run" } }, true);
  expect(talkFor(fake.phone, MACHINE, TOKEN)).toBe(talk);
  await settle();
  expect(words(talk).at(-1)).toBe("While locked");
  expect(fake.phone.conversationFollow).toHaveBeenCalledTimes(1);
});

test("another session lets the last one go", async () => {
  const fake = machine();
  const first = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  const second = talkFor(fake.phone, MACHINE, "tok-2");
  expect(first.closed).toBe(true);
  expect(second).not.toBe(first);
});

test("a page waiting to open in the machine's browser can be answered only there", async () => {
  const fake = machine(
    snapshot({
      state: "asking",
      turn: true,
      requests: [
        {
          type: "permissionAsked",
          request: "r1",
          call: null,
          parent: null,
          tool: "browser_open",
          page: "https://example.com",
        } as never,
      ],
    }),
  );
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  expect(onlyOnTheMachine(talk.conversation)).toBe(true);
});
