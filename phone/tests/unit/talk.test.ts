import { question } from "../conduct";
import { images, journal, pictures, turn } from "../presentationTurn";
import { machine as listedMachine, session } from "../lists";
import { flushSync } from "svelte";
import type { IntegratedEventBody, IntegratedHistory, IntegratedSnapshot } from "../../src/core";
import { followGate, lock } from "../../src/gate.svelte";
import { clearOutboxes, outboxOf, savedOutboxes } from "../../src/outbox.svelte";
import { LOCKED, NOT_RUNNING } from "../../src/phone";
import { closeTalk, onlyOnTheMachine, Talk, talkFor } from "../../src/talk.svelte";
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

function said(message: string, text: string, state: "sent" | "queued" = "sent"): Extract<IntegratedEventBody, { type: "message" }> {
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
  fake.answerCall("integrated_history", () => structuredClone(HISTORY));
  fake.answerCall("integrated_send", (params) => {
    if (run === null) throw { message: NOT_RUNNING };
    fake.tellItem({ event: { ...said(params.message as string, params.text as string), id: "run-2" } });
    return null;
  });
  fake.answerCall("sessions_held_resume", () => {
    run = snapshot();
    return { id: "run-2", machine: MACHINE, token: TOKEN };
  });
  return {
    ...fake,
    setRun(next: IntegratedSnapshot | null) {
      run = next;
    },
  };
}

/** A start the test ends, of a machine whose sessions run once started. */
function slowStart(fake: ReturnType<typeof fakePhone>) {
  const running = new Set<string>();
  const sends: { token: string; text: unknown }[] = [];
  let end: () => void = () => {};
  const up = (token: string) => {
    if (!running.has(token)) throw { message: NOT_RUNNING };
  };
  fake.answerCall("integrated_snapshot", (_, { token }) => {
    up(token);
    return snapshot();
  });
  fake.answerCall("integrated_history", () => ({ items: [], cut: false }));
  fake.answerCall("integrated_send", (params, { token }) => {
    up(token);
    sends.push({ token, text: params.text });
    return null;
  });
  fake.answerCall("sessions_held_resume", (_, of) =>
    new Promise((done) => {
      end = () => {
        running.add(of.token);
        done({ id: `run-${of.token}`, ...of });
      };
    }),
  );
  return { running, sends, end: () => end() };
}

const standing = (talk: Talk) => Object.values(talk.conversation.messages).map((message) => [message.text, message.state]);

afterEach(() => {
  closeTalk();
  clearOutboxes();
  lock.state = "starting";
});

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

test("items missed that say to read again have the conversation read whole once", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.tellItem({ again: "missed" }, true);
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
    throw { message: "Start refused." };
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Go on");
  const [failed] = Object.values(talk.conversation.messages).filter((message) => message.text === "Go on");
  expect(failed?.error).toBe("Start refused.");
});

test("writing reads the turn again after a manual unread mark", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  talk.markRead(5);
  await talk.send("Reply");
  expect(fake.calls.filter(call => call.method === "sessions_held_read").map(call => call.params))
    .toEqual([{ turn: 5 }, { turn: 5 }]);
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

test("a message goes to the session it was written to, also once another is open", async () => {
  const fake = fakePhone();
  const { sends, running, end } = slowStart(fake);
  running.add("tok-2");
  const first = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  void first.send("Delete the old branch");
  await settle();
  const second = talkFor(fake.phone, MACHINE, "tok-2");
  await settle();
  end();
  await settle();
  expect(sends).toEqual([{ token: TOKEN, text: "Delete the old branch" }]);
  expect(standing(second)).toEqual([]);
  expect(fake.followed()).toEqual({ machine: MACHINE, token: "tok-2" });
  expect(fake.calls.some((call) => call.method === "integrated_snapshot" && call.token === "tok-2")).toBe(true);
});

test("a start that answers for another session sends nothing", async () => {
  const fake = machine(null);
  fake.answerCall("sessions_held_resume", () => ({ id: "run-2", machine: "laptop", token: TOKEN }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Go on");
  expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(1);
  expect(standing(talk).at(-1)).toEqual(["Go on", "failed"]);
});

test("an item of the same token on another machine is passed over", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.tellItem({ machine: "laptop", event: { ...said("m2", "Elsewhere"), id: "run" } });
  await settle();
  expect(words(talk)).not.toContain("Elsewhere");
});

test("a message written before going back to the list is sent once the session has started", async () => {
  const fake = fakePhone();
  const { sends, end } = slowStart(fake);
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  void talk.send("Go on");
  await settle();
  closeTalk();
  end();
  await settle();
  expect(sends).toEqual([{ token: TOKEN, text: "Go on" }]);
});

test("a message that waits for a start is there when the session is opened again meanwhile", async () => {
  const fake = fakePhone();
  const { end } = slowStart(fake);
  void talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  void talkFor(fake.phone, MACHINE, TOKEN).send("Go on");
  await settle();
  closeTalk();
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  expect(standing(talk)).toEqual([["Go on", "sending"]]);
  expect(talk.starting).toBe(true);
  end();
  await settle();
  expect(talk.starting).toBe(false);
  expect(talk.running).toBe(true);
});

test("a message that failed is there, marked, after the conversation is read again and after leaving it", async () => {
  const fake = machine();
  fake.answerCall("integrated_send", () => {
    throw { message: "connection closed" };
  });
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  await talk.send("A long text I typed");
  fake.tellItem({ again: "missed" });
  await settle();
  expect(standing(talk).at(-1)).toEqual(["A long text I typed", "failed"]);
  closeTalk();
  const again = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  const message = Object.values(again.conversation.messages).at(-1)!;
  expect([message.text, message.state, message.error]).toEqual(["A long text I typed", "failed", "connection closed"]);

  again.putBack(message);
  expect(outboxOf(MACHINE, TOKEN).text).toBe("A long text I typed");
  fake.tellItem({ again: "missed" });
  await settle();
  expect(words(again)).not.toContain("A long text I typed");
});

test("a message the machine took after all stands once, sent, when the answer to it was lost", async () => {
  const fake = machine();
  let id = "";
  fake.answerCall("integrated_send", (params) => {
    id = params.message as string;
    throw { message: "connection closed" };
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Go on");
  fake.tellItem({ event: { ...said(id, "Go on"), id: "run" } });
  expect(standing(talk).at(-1)).toEqual(["Go on", "sent"]);
  fake.tellItem({ event: { type: "turnStarted", messages: [id], id: "run" } });
  expect(outboxOf(MACHINE, TOKEN).unsent).toEqual([]);
});

test("what was written is gone once it is cleared, and a message on its way is sent no more", async () => {
  const fake = fakePhone();
  const { sends, end } = slowStart(fake);
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  outboxOf(MACHINE, TOKEN).text = "Half a thought";
  void talk.send("Go on");
  await settle();
  closeTalk();
  clearOutboxes();
  end();
  await settle();
  expect(sends).toEqual([]);
  expect(outboxOf(MACHINE, TOKEN).text).toBe("");
  expect(outboxOf(MACHINE, TOKEN).unsent).toEqual([]);
});

test("an item told while the missed ones are asked for is taken", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const missed = fake.tellItem({ event: { ...said("m2", "One"), id: "run" } }, true);
  let release: () => void = () => {};
  vi.mocked(fake.phone.conversationSince).mockImplementationOnce(
    () => new Promise((done) => (release = () => done([missed]))),
  );
  const catching = talk.catchUp();
  fake.tellItem({ event: { ...said("m3", "Two"), id: "run" } });
  release();
  await catching;
  expect(words(talk).slice(-2)).toEqual(["One", "Two"]);
});

test("an item told before the answer to the follow is in is taken", async () => {
  const fake = machine();
  const follow = fake.phone.conversationFollow;
  fake.phone.conversationFollow = async (...of) => {
    const n = await follow(...of);
    fake.tellItem({ event: { ...said("m2", "At once"), id: "run" } });
    return n;
  };
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await settle();
  expect(words(talk).at(-1)).toBe("At once");
});

test("told to read again while it reads, it reads once more", async () => {
  const fake = fakePhone();
  let run = 1;
  let release: () => void = () => {};
  let reads = 0;
  fake.answerCall("integrated_snapshot", () => snapshot({ settings: { model: `run-${run}`, mode: null, effort: null } }));
  fake.answerCall("integrated_history", () => {
    reads += 1;
    return reads > 1 ? HISTORY : new Promise((done) => (release = () => done(HISTORY)));
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  const opening = talk.open();
  await settle();
  run = 2;
  fake.tellItem({ again: "run" });
  release();
  await opening;
  expect(reads).toBe(2);
  expect(talk.conversation.settings.model).toBe("run-2");
});

test("a turn that ended while a core that numbers no events was read stays ended", async () => {
  const fake = machine(snapshot({ state: "working", turn: true }));
  let release: () => void = () => {};
  fake.answerCall("integrated_history", () => new Promise((done) => (release = () => done(HISTORY))));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  const opening = talk.open();
  await settle();
  fake.tellItem({
    event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1, usage: null, id: "run" },
  });
  fake.tellItem({ event: { type: "state", state: "idle", id: "run" } });
  release();
  await opening;
  expect([talk.conversation.state, talk.conversation.working]).toEqual(["idle", false]);
});

test("an event that comes late, which the snapshot holds already, is passed over", async () => {
  const fake = machine(snapshot({ seq: 7, state: "idle" } as Partial<IntegratedSnapshot>));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.tellItem({ event: { type: "state", state: "working", id: "run", seq: 6 } });
  expect(talk.conversation.state).toBe("idle");
  fake.tellItem({ event: { type: "state", state: "working", id: "run", seq: 8 } });
  expect(talk.conversation.state).toBe("working");
});

test("an app locked while it reads opens the conversation once unlocked", async () => {
  const fake = machine();
  const stop = followGate(fake.phone);
  await settle();
  const answer = (value: unknown) => () => {
    if (lock.state === "locked") throw { message: LOCKED };
    return value;
  };
  fake.answerCall("integrated_snapshot", answer(snapshot()));
  fake.answerCall("integrated_history", answer(HISTORY));
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  expect(talk.phase).toBe("reading");
  fake.tell({ state: "open", ask: false });
  await settle();
  expect(talk.phase).toBe("open");
  expect(words(talk)).toEqual(["What is in the folder?", "Three files."]);
  stop();
});

test("a message written as the app locks goes out once it opens", async () => {
  const fake = machine();
  const stop = followGate(fake.phone);
  await settle();
  fake.tell({ state: "open", ask: false });
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  const sent: unknown[] = [];
  fake.answerCall("integrated_send", (params) => {
    if (lock.state !== "open") throw { message: LOCKED };
    sent.push(params.text);
    return null;
  });
  fake.tell({ state: "locked", ask: false });
  void talk.send("Go on");
  await settle();
  expect(standing(talk).at(-1)).toEqual(["Go on", "sending"]);
  fake.tell({ state: "open", ask: false });
  await settle();
  expect(sent).toEqual(["Go on"]);
  stop();
});

/** A machine that takes every message, and the history and the waiting
    messages it answers with, which the test fills. */
function taking(over: Partial<IntegratedSnapshot> = {}) {
  const fake = fakePhone();
  const state = { runs: true, items: [] as IntegratedHistory["items"], waiting: [] as IntegratedSnapshot["messages"] };
  fake.answerCall("integrated_snapshot", () => {
    if (!state.runs) throw { message: NOT_RUNNING };
    return snapshot({ ...over, messages: [...state.waiting] });
  });
  fake.answerCall("integrated_history", () => ({ items: [...state.items], cut: false }));
  fake.answerCall("integrated_send", () => null);
  const sent = () => fake.calls.filter((call) => call.method === "integrated_send").map((call) => call.params as { message: string; text: string });
  const event = (body: IntegratedEventBody) => fake.tellItem({ event: { ...body, id: "run" } });
  const moved = (message: string, state: "taken" | "dropped" | "withdrawn", error: string | null = null) =>
    event({ type: "message", message, state, error, text: null, images: [] });
  return { ...fake, state, sent, event, moved };
}

const marks = (talk: Talk) => Object.values(talk.conversation.messages).map((message) => [message.text, message.state, message.error]);

test("a message its run ended before taking stays, not answered, and goes again as a new one", async () => {
  const fake = taking({ state: "working", turn: true });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("A long text I typed");
  const [{ message }] = fake.sent();
  fake.event(said(message, "A long text I typed", "queued"));
  fake.moved(message, "dropped", "the agent ended before it took the message");
  fake.state.runs = false;
  fake.tellItem({ again: "run" });
  await settle();
  const left = [["A long text I typed", "dropped", "the agent ended before it took the message"]];
  expect(marks(talk)).toEqual(left);
  fake.tellItem({ again: "missed" });
  await settle();
  expect(marks(talk)).toEqual(left);

  fake.state.runs = true;
  talk.putBack(Object.values(talk.conversation.messages)[0]);
  await talk.send(outboxOf(MACHINE, TOKEN).text);
  expect(fake.sent()).toHaveLength(2);
  expect(fake.sent()[1].message).not.toBe(message);
});

test("a message whose run ended unheard is there, not answered, once the conversation is read again", async () => {
  const fake = taking({ state: "working", turn: true });
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  await talk.send("Go on");
  closeTalk();
  fake.state.runs = false;
  const again = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  expect(marks(again)).toEqual([["Go on", "dropped", "the agent did not take it"]]);
});

test("a message that waits is kept, and let go of once the agent took it or it was taken back", async () => {
  const fake = taking({ state: "working", turn: true });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await Promise.all([talk.send("One"), talk.send("Two"), talk.send("Three")]);
  const [one, two, three] = fake.sent().map((sent) => sent.message);
  for (const [id, text] of [[one, "One"], [two, "Two"], [three, "Three"]]) {
    fake.event(said(id, text, "queued"));
    fake.state.waiting.push({ type: "message", message: id, state: "queued", error: null, text, images: [] });
  }
  fake.tellItem({ again: "missed" });
  await settle();
  const unsent = () => outboxOf(MACHINE, TOKEN).unsent.map((message) => message.text);
  expect(unsent()).toEqual(["One", "Two", "Three"]);
  expect(standing(talk).map(([, state]) => state)).toEqual(["queued", "queued", "queued"]);
  fake.moved(one, "taken");
  expect(unsent()).toEqual(["Two", "Three"]);
  fake.event({ type: "turnStarted", messages: [two] });
  expect(unsent()).toEqual(["Three"]);
  await talk.takeBack(talk.conversation.messages[three]);
  expect(unsent()).toEqual([]);
  expect(outboxOf(MACHINE, TOKEN).text).toBe("Three");
});

test("a message taken while the conversation is read is not said to be unanswered", async () => {
  const fake = taking({ state: "working", turn: true });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Go on");
  const [{ message }] = fake.sent();
  let reads = 0;
  // Taken between the history's answer and the snapshot's.
  fake.answerCall("integrated_history", () => {
    reads += 1;
    return { items: reads === 1 ? [] : [{ at: 1, event: said(message, "Go on") }], cut: false };
  });
  fake.tellItem({ again: "missed" });
  await settle();
  expect(standing(talk)).toEqual([["Go on", "sent"]]);
  expect(outboxOf(MACHINE, TOKEN).unsent).toEqual([]);
});

test("a message is known by its words in a history that keeps ids of its own", async () => {
  const fake = taking();
  fake.state.items = [{ at: 1, event: said("step-1", "Go on") }];
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Go on");
  fake.tellItem({ again: "missed" });
  await settle();
  expect(standing(talk)).toEqual([
    ["Go on", "sent"],
    ["Go on", "dropped"],
  ]);
  fake.state.items.push({ at: 2, event: said("step-2", "Go on") });
  fake.tellItem({ again: "missed" });
  await settle();
  expect(standing(talk)).toEqual([
    ["Go on", "sent"],
    ["Go on", "sent"],
  ]);
  expect(outboxOf(MACHINE, TOKEN).unsent).toEqual([]);
});

/** Sends `text` with its answer lost, and puts it back. `arrived` is told
    its id before the answer is lost. */
async function lostAndPutBack(fake: ReturnType<typeof taking>, talk: Talk, text: string, arrived: (id: string) => void = () => {}) {
  fake.answerCall("integrated_send", (params) => {
    arrived(params.message as string);
    throw { message: "connection closed" };
  });
  await talk.send(text);
  fake.answerCall("integrated_send", () => null);
  talk.putBack(Object.values(talk.conversation.messages).find((message) => message.state === "failed")!);
  return fake.sent().at(-1)!.message;
}

test("a message put back and sent again unchanged keeps its id", async () => {
  const fake = taking();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const id = await lostAndPutBack(fake, talk, "Push it");
  await talk.send(outboxOf(MACHINE, TOKEN).text);
  expect(fake.sent().map((sent) => sent.message)).toEqual([id, id]);
  expect(standing(talk).map(([text]) => text)).toEqual(["Push it"]);
});

test("a message put back that had got there is not sent again, and stands where it went", async () => {
  const fake = taking();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await lostAndPutBack(fake, talk, "Push it", (id) => fake.state.items.push({ at: 1, event: said(id, "Push it") }));
  await talk.send(outboxOf(MACHINE, TOKEN).text);
  await settle();
  expect(fake.sent()).toHaveLength(1);
  expect(standing(talk)).toEqual([["Push it", "sent"]]);
  expect(outboxOf(MACHINE, TOKEN).unsent).toEqual([]);
});

test("a message the machine says it was sent already counts as sent", async () => {
  const fake = taking({ state: "working", turn: true });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const id = await lostAndPutBack(fake, talk, "Push it");
  fake.answerCall("integrated_send", () => {
    fake.state.waiting.push({ type: "message", message: id, state: "queued", error: null, text: "Push it", images: [] });
    throw { message: `message ${id} was sent already` };
  });
  await talk.send(outboxOf(MACHINE, TOKEN).text);
  await settle();
  expect(standing(talk)).toEqual([["Push it", "queued"]]);
});

test("changed words go under a new id, once the history said what became of the old ones", async () => {
  const fake = taking();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const id = await lostAndPutBack(fake, talk, "Push it", (id) => fake.state.items.push({ at: 1, event: said(id, "Push it") }));
  const from = fake.calls.length;
  await talk.send("Push it to main");
  const methods = fake.calls.slice(from).map((call) => call.method);
  expect(methods.indexOf("integrated_history")).toBeGreaterThanOrEqual(0);
  expect(methods.indexOf("integrated_history")).toBeLessThan(methods.indexOf("integrated_send"));
  expect(fake.sent().at(-1)).toMatchObject({ text: "Push it to main" });
  expect(fake.sent().at(-1)!.message).not.toBe(id);
  await settle();
  expect(standing(talk).map(([text]) => text)).toEqual(["Push it", "Push it to main"]);
});

test("where the history cannot say what became of a message, the next waits for the user once", async () => {
  const fake = taking();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await lostAndPutBack(fake, talk, "Push it");
  fake.answerCall("integrated_history", () => {
    throw { message: "No history there." };
  });
  await talk.send("Push it to main");
  expect(fake.sent()).toHaveLength(1);
  const [stays] = Object.values(talk.conversation.messages);
  expect([stays.text, stays.state, stays.error]).toEqual([
    "Push it to main",
    "dropped",
    "an earlier try may have got there, and the history does not say for sure. Put it back and send it to send it anyway",
  ]);
  talk.putBack(stays);
  await talk.send("Push it to main");
  expect(fake.sent().map((sent) => sent.message).slice(1)).toEqual([stays.id]);
});

test("messages that wait for one start go in the order written, each once the one before is answered", async () => {
  const fake = fakePhone();
  const { end } = slowStart(fake);
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const all = [talk.send("First"), talk.send("Second")];
  await settle();
  const answers: (() => void)[] = [];
  const sent: unknown[] = [];
  fake.answerCall("integrated_send", (params) => {
    sent.push(params.text);
    return new Promise((done) => answers.push(() => done(null)));
  });
  end();
  await settle();
  expect(sent).toEqual(["First"]);
  answers[0]();
  await settle();
  expect(sent).toEqual(["First", "Second"]);
  answers[1]();
  await Promise.all(all);
});

test("a start that fails fails every message that waits for it", async () => {
  const fake = machine(null);
  fake.answerCall("sessions_held_resume", () => {
    throw { message: "Start refused." };
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await Promise.all([talk.send("First"), talk.send("Second")]);
  expect(fake.calls.filter((call) => call.method === "sessions_held_resume")).toHaveLength(1);
  expect(standing(talk).slice(-2)).toEqual([
    ["First", "failed"],
    ["Second", "failed"],
  ]);
});

const ASK = { type: "questionAsked", request: "ask-1", call: null, parent: null, questions: [{ question: "Which?", options: [], secret: false }] } as const;

for (const refusal of [{ message: LOCKED }, { message: "The machine is not reachable." }, { message: "refused" }]) {
  test(`an answer refused with ${refusal.message} is never replayed`, async () => {
    const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    await talk.open();
    fake.answerCall("integrated_reply", () => { throw refusal; });
    await talk.reply("ask-1", [["words"]]);
    expect(talk.conversation.open[0].answering).toBe(false);
    expect(talk.conversation.open[0].error).toContain("Not sent");
    expect(fake.calls.filter((call) => call.method === "integrated_reply")).toHaveLength(1);
    talk.close();
  });
}

test("an answer names the displayed run and session and ignores a double tap", async () => {
  const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  let finish!: () => void;
  fake.answerCall("integrated_reply", () => new Promise<void>((done) => { finish = done; }));
  const sent = talk.reply("ask-1", [["words"]]);
  await talk.reply("ask-1", [["words"]]);
  await vi.waitFor(() => expect(fake.calls.filter((call) => call.method === "integrated_reply")).toHaveLength(1));
  const calls = fake.calls.filter((call) => call.method === "integrated_reply");
  expect(calls).toHaveLength(1);
  expect(calls[0]).toMatchObject({ machine: MACHINE, token: TOKEN, params: { run: "run-2", request: "ask-1", answers: [["words"]] } });
  finish();
  await sent;
  talk.close();
});

for (const present of [true, false]) {
  test(`an unsure answer asks the machine and never repeats, request present ${present}`, async () => {
    const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    await talk.open();
    fake.answerCall("integrated_reply", () => {
      fake.setRun(snapshot({ run: "run-2", requests: present ? [ASK as never] : [] }));
      throw { message: "the connection closed", unsure: true };
    });
    await talk.reply("ask-1", [["words"]]);
    await vi.waitFor(() => expect(talk.answerNotice).toContain(present ? "did not get there" : "settled"));
    expect(fake.calls.filter((call) => call.method === "integrated_reply")).toHaveLength(1);
    talk.close();
  });
}

test("a vanished request returns its draft words to the composer", async () => {
  const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const box = outboxOf(MACHINE, TOKEN);
  box.keepAsk(talk.askKey("ask-1"), { own: ["half written"], secret: [false] });
  fake.setRun(snapshot({ run: "run-3", requests: [ASK as never] }));
  await talk.retry();
  expect(box.text).toContain("half written");
  expect(talk.answerNotice).toContain("composer");
  talk.close();
});

for (const failure of [null, { message: LOCKED }, { message: "the connection closed", unsure: true }]) {
  test(`stop names the displayed run and is never replayed: ${failure?.message ?? "taken"}`, async () => {
    const fake = machine(snapshot({ run: "run-2", turn: true }));
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    await talk.open();
    fake.answerCall("integrated_interrupt", () => { if (failure) throw failure; });
    await talk.stop();
    if (failure && "unsure" in failure) await vi.waitFor(() => expect(talk.stopError).toContain("did not get there"));
    const calls = fake.calls.filter((call) => call.method === "integrated_interrupt");
    expect(calls).toHaveLength(1);
    expect(calls[0].params).toMatchObject({ run: "run-2" });
    if (failure && !("unsure" in failure)) expect(talk.conversation.interrupting).toBe(false);
    talk.close();
  });
}

for (const why of ["The session has started again since.", "The session is not waiting on that"] ) {
  test(`a stale answer reads again after the event grace: ${why}`, async () => {
    vi.useFakeTimers();
    const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    try {
      await talk.open();
      fake.answerCall("integrated_reply", () => { throw { message: why }; });
      await talk.reply("ask-1", [["words"]]);
      expect(talk.conversation.open[0].answering).toBe(true);
      await vi.advanceTimersByTimeAsync(1000);
      expect(talk.conversation.open[0].answering).toBe(false);
      expect(fake.calls.filter((call) => call.method === "integrated_reply")).toHaveLength(1);
    } finally { talk.close(); vi.useRealTimers(); }
  });
}

test("an answered event settles an unsure answer before its snapshot returns", async () => {
  const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  let finish!: (value: IntegratedSnapshot) => void;
  fake.answerCall("integrated_reply", () => { throw { message: "closed", unsure: true }; });
  fake.answerCall("integrated_snapshot", () => new Promise<IntegratedSnapshot>((done) => { finish = done; }));
  await talk.reply("ask-1", [["words"]]);
  fake.tellItem({ event: { id: "run-2", type: "answered", request: "ask-1", choice: "allow", answers: [["words"]], message: null } });
  finish(snapshot({ run: "run-2", requests: [ASK as never] }));
  await settle();
  expect(talk.conversation.open).toHaveLength(0);
  expect(talk.answerNotice).not.toContain("did not get there");
  talk.close();
});

it("does not resend a send acknowledged as completed after locking", async () => {
  const fake = fakePhone();
  fake.answerCall("integrated_send", () => { throw { message: "Command completed while locked.", completed: true }; });
  await fake.phone.conversationFollow("studio", "tok-1");
  const box = outboxOf("studio", "tok-1");
  await box.send(fake.phone, crypto.randomUUID(), "once", [], 0);
  expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(1);
  expect(box.unsent[0]?.state).toBe("held");
});

it.each([false, true])("restores a completed locked withdrawal only in its original outbox (cleared: %s)", async (cleared) => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Keep this text");
  const message = Object.values(talk.conversation.messages).find((m) => m.text === "Keep this text")!;
  message.images = [{ mediaType: "image/png", data: "saved" }] as typeof message.images;
  fake.answerCall("integrated_withdraw", () => {
    fake.tellItem({ event: { type: "message", id: "run", message: message.id, state: "withdrawn", error: null, text: null, images: [] } });
    if (cleared) clearOutboxes();
    throw { message: "Command completed while locked.", completed: true };
  });
  const box = outboxOf(MACHINE, TOKEN);
  await talk.takeBack(message);
  expect(box.text).toBe(cleared ? "" : "Keep this text");
  expect(box.images).toEqual(cleared ? [] : message.images);
  expect(outboxOf("other-account", TOKEN).text).toBe("");
  expect(fake.calls.filter((c) => c.method === "integrated_withdraw")).toHaveLength(1);
});

it("acknowledges completed configuration and send-now without private results or a false failure", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const settings = { ...talk.conversation.settings };
  for (const method of ["integrated_configure", "integrated_send_now"] as const)
    fake.answerCall(method, () => { throw { completed: true }; });
  await talk.configure({ model: "sonnet" });
  expect(talk.configureError).toBeNull();
  expect(talk.conversation.settings).toEqual(settings);
  await talk.sendNow();
});

it("continues a send after a completed locked resume without restarting it", async () => {
  const fake = machine(null);
  fake.answerCall("sessions_held_resume", () => {
    fake.setRun(snapshot());
    throw { completed: true };
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("After starting");
  expect(fake.calls.filter((c) => c.method === "integrated_send")).toHaveLength(2);
  expect(outboxOf(MACHINE, TOKEN).unsent.at(-1)?.state).toBe("held");
  expect(fake.calls.filter((c) => c.method === "sessions_held_resume")).toHaveLength(1);
});

for (const method of ["integrated_answer", "integrated_reply"] as const) {
  test(`${method} completed across a lock clears its draft without a retry or failure`, async () => {
    const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    await talk.open();
    const box = outboxOf(MACHINE, TOKEN);
    box.keepAsk(talk.askKey("ask-1"), { own: ["saved words"], secret: [false] });
    fake.answerCall(method, () => { throw { completed: true }; });
    if (method === "integrated_reply") await talk.reply("ask-1", [["saved words"]]);
    else await talk.answer("ask-1", "allow");
    expect(box.asked).toHaveLength(0);
    expect(talk.conversation.open[0].error).toBeNull();
    expect(fake.calls.filter((call) => call.method === method)).toHaveLength(1);
    fake.setRun(snapshot({ run: "run-2", requests: [] }));
    await talk.retry();
    expect(talk.conversation.open).toHaveLength(0);
    expect(box.text).toBe("");
    talk.close();
  });
}

test("a completed Stop waits for the machine after unlock without claiming failure", async () => {
  const fake = machine(snapshot({ run: "run-2", turn: true }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.answerCall("integrated_interrupt", () => { throw { completed: true }; });
  await talk.stop();
  expect(talk.stopError).toBeNull();
  fake.setRun(snapshot({ run: "run-2", turn: false }));
  await talk.retry();
  expect(talk.conversation.interrupting).toBe(false);
  expect(fake.calls.filter((call) => call.method === "integrated_interrupt")).toHaveLength(1);
  talk.close();
});

test("a new daemon with reused ids releases the old draft, while a reconnect preserves it", async () => {
  const fake = machine(snapshot({ instance: "boot-a", run: "int-1", requests: [ASK as never] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const box = outboxOf(MACHINE, TOKEN);
  box.keepAsk(talk.askKey("ask-1"), { own: ["old draft"], secret: [false] });
  const key = talk.askKey("ask-1");
  await talk.retry();
  expect(talk.askKey("ask-1")).toBe(key);
  fake.setRun(snapshot({ instance: "boot-b", run: "int-1", requests: [ASK as never] }));
  await talk.retry();
  expect(talk.askKey("ask-1")).not.toBe(key);
  expect(box.text).toContain("old draft");
  talk.close();
});

for (const secret of [false, true]) test(`reply evidence releases text and settled entries (secret ${secret})`, async () => {
  const ask = { ...ASK, questions: [{ ...ASK.questions[0], secret }] };
  const fake = machine(snapshot({ run: "run-2", requests: [ask as never] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const box = outboxOf(MACHINE, TOKEN);
  box.keepAsk(talk.askKey("ask-1"), { own: ["private payload"], secret: [secret] });
  if (secret) expect(box.ask(talk.askKey("ask-1"))?.own).toEqual([""]);
  await talk.reply("ask-1", [["private payload"]]);
  expect(JSON.stringify([...box.deliveries.values()])).not.toContain("private payload");
  expect([...box.deliveries.values()].every((delivery) => delivery.evidence === null)).toBe(true);
  fake.setRun(snapshot({ run: "run-2", requests: [] }));
  await talk.retry();
  expect(box.deliveries.size).toBe(0);
  expect(box.asked).toEqual([]);
  talk.close();
});

test.each([false, true])("a late receipt reconciles the phone after put-back=%s", async (putBack) => {
  const fake = machine();
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  await talk.send("late words");
  const message = Object.values(talk.conversation.messages).find((message) => message.text === "late words")!;
  const dropped = { ...said(message.id, "late words"), state: "dropped" as const, error: "Not confirmed by the agent. It may still arrive." };
  const receipt = { ...dropped, state: "taken" as const, error: null };
  outboxOf(MACHINE, TOKEN).reconcile([message.id], { history: null, waiting: [dropped] });
  expect(outboxOf(MACHINE, TOKEN).unsent[0].state).toBe("dropped");
  talk.conversation.apply(dropped);
  if (putBack) talk.putBack(message);
  fake.answerCall("integrated_snapshot", () => snapshot({ messages: [receipt] }));
  closeTalk();
  const again = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  // It stands in the history that was read, and is not drawn after it.
  expect(words(again)).not.toContain("late words");
  expect(outboxOf(MACHINE, TOKEN).unsent).toHaveLength(0);
});

for (const method of ["integrated_history", "integrated_snapshot"] as const) {
  test(`a failed ${method} after a gap preserves the open conversation`, async () => {
    const fake = machine();
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    await talk.open();
    const shown = talk.conversation;
    fake.answerCall(method, () => { throw { message: "Timed out" }; });
    fake.tellItem({ event: { ...said("lost", "Lost"), id: "run" } }, true);
    fake.forgetItems();
    fake.tellItem({ event: { ...said("after", "After"), id: "run" } });
    await settle();
    expect(talk.conversation).toBe(shown);
    expect(talk.phase).toBe("open");
    expect(words(talk)).toContain("Three files.");
    talk.close();
  });
}

test("a first failed history read explains the failure and can be retried", async () => {
  const fake = machine();
  fake.answerCall("integrated_history", () => { throw { message: "Timed out" }; });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  expect(talk.phase).toBe("failed");
  expect(talk.why).toBe("Timed out");
  fake.answerCall("integrated_history", () => structuredClone(HISTORY));
  await talk.retry();
  expect(talk.phase).toBe("open");
  expect(words(talk)).toContain("Three files.");
  talk.close();
});

test("a failed refresh retries by itself", async () => {
  vi.useFakeTimers();
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    const shown = talk.conversation;
    fake.answerCall("integrated_history", () => { throw { message: "Timed out" }; });
    await talk.retry();
    expect(talk.conversation).toBe(shown);
    fake.answerCall("integrated_history", () => structuredClone(HISTORY));
    await vi.advanceTimersByTimeAsync(1000);
    expect(talk.catchingUp).toBe(false);
    expect(words(talk)).toContain("Three files.");
  } finally {
    talk.close();
    vi.useRealTimers();
  }
});

for (const cut of [false, true]) {
  test(`a successful shorter history is authoritative, cut=${cut}`, async () => {
    const fake = machine();
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    try {
      await talk.open();
      fake.answerCall("integrated_history", () => ({ items: [{ at: 2_000, event: said("fresh", "A fresh conversation") }], cut }));
      await talk.retry();
      expect(words(talk)).toEqual(["A fresh conversation"]);
      expect(talk.catchingUp).toBe(false);
    } finally { talk.close(); }
  });
}

for (const missing of [null, "The session has no conversation to read."]) {
  test(`missing history (${missing}) restores the live snapshot and stops retrying`, async () => {
    vi.useFakeTimers();
    const fake = machine(snapshot({ run: "run-2" }));
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    try {
      await talk.open();
      fake.setRun(snapshot({ run: "run-2", messages: [said("new", "Snapshot message", "queued") as never] }));
      fake.answerCall("integrated_history", () => { if (missing) throw { message: missing }; return null; });
      await talk.retry();
      expect(words(talk)).toContain("Three files.");
      expect(words(talk)).toContain("Snapshot message");
      expect(talk.phase).toBe("open");
      expect(talk.catchingUp).toBe(false);
      await vi.advanceTimersByTimeAsync(120_000);
      const calls = fake.calls.filter((call) => call.method === "integrated_history").length;
      expect(calls).toBe(5);
      await vi.advanceTimersByTimeAsync(120_000);
      expect(fake.calls.filter((call) => call.method === "integrated_history")).toHaveLength(calls);
      expect(talk.catchingUp).toBe(false);
    } finally { talk.close(); vi.useRealTimers(); }
  });
}

for (const missing of [null, "The session has no conversation to read."]) {
  test(`missing history (${missing}) of a session at rest leaves what is shown`, async () => {
    vi.useFakeTimers();
    const fake = machine();
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    try {
      await talk.open();
      expect(words(talk)).toContain("Three files.");
      fake.setRun(null);
      fake.answerCall("integrated_history", () => { if (missing) throw { message: missing }; return null; });
      await talk.retry();
      expect(talk.running).toBe(false);
      expect(talk.phase).toBe("open");
      expect(words(talk)).toContain("Three files.");
      fake.answerCall("integrated_history", () => structuredClone(HISTORY));
      await vi.advanceTimersByTimeAsync(120_000);
      expect(words(talk)).toContain("Three files.");
      expect(talk.catchingUp).toBe(false);
    } finally { talk.close(); vi.useRealTimers(); }
  });
}

for (const background of ["locked", "hidden", "disconnected"] as const) {
  test(`retry pauses while ${background} and resumes immediately with a pending timer`, async () => {
    vi.useFakeTimers();
    const fake = machine();
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
    const connection = (held: boolean) => fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: MACHINE, follows: held ? "held" : "away" } as never] });
    const active = (yes: boolean) => {
      if (background === "locked") fake.tell({ state: yes ? "open" : "locked", ask: false });
      if (background === "hidden") { visibility.mockReturnValue(yes ? "visible" : "hidden"); document.dispatchEvent(new Event("visibilitychange")); }
      if (background === "disconnected") connection(yes);
    };
    try {
      await talk.open();
      fake.answerCall("integrated_history", () => { throw { message: "Timed out" }; });
      await talk.retry();
      active(false);
      const calls = fake.calls.length;
      await vi.advanceTimersByTimeAsync(120_000);
      expect(fake.calls).toHaveLength(calls);
      fake.answerCall("integrated_history", () => structuredClone(HISTORY));
      active(true);
      await vi.advanceTimersByTimeAsync(0);
      expect(talk.catchingUp).toBe(false);
      expect(fake.calls.length).toBeGreaterThan(calls);
      // A new failure has a pending timer; returning must not wait for it.
      await talk.retry();
      fake.answerCall("integrated_history", () => { throw { message: "Timed out" }; });
      await talk.retry();
      active(false);
      fake.answerCall("integrated_history", () => structuredClone(HISTORY));
      active(true);
      await vi.advanceTimersByTimeAsync(0);
      expect(talk.catchingUp).toBe(false);
    } finally { talk.close(); visibility.mockRestore(); vi.useRealTimers(); }
  });
}

test("events during a failed follow and a successful reread are laid exactly once", async () => {
  const fake = machine(snapshot({ run: "run-2", seq: 0 }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    let fail!: (reason: unknown) => void;
    vi.mocked(fake.phone.conversationFollow).mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
    const reading = talk.retry();
    fake.tellItem({ event: { id: "run-2", seq: 1, type: "text", block: "live", parent: null, text: "One", done: false } });
    fail({ message: "Follow failed" });
    await reading;
    expect(words(talk).filter((text) => text === "One")).toHaveLength(1);
    fake.tellItem({ event: { id: "run-2", seq: 2, type: "text", block: "live", parent: null, text: "Two", done: false } });
    expect(words(talk)).toContain("OneTwo");
    fake.answerCall("integrated_history", () => ({ ...HISTORY, items: [...HISTORY.items, { at: 2_000, event: { type: "text", block: "live", parent: null, text: "OneTwo", done: false } }] }));
    let finish!: (value: IntegratedSnapshot) => void;
    fake.answerCall("integrated_snapshot", () => new Promise((resolve) => { finish = resolve; }));
    const again = talk.retry();
    await vi.waitFor(() => expect(finish).toBeDefined());
    fake.tellItem({ event: { id: "run-2", seq: 3, type: "text", block: "live", parent: null, text: "Three", done: false } });
    finish(snapshot({ run: "run-2", seq: 0 }));
    await again;
    expect(words(talk).filter((text) => text.startsWith("One"))).toEqual(["OneTwoThree"]);
    expect(talk.catchingUp).toBe(false);
  } finally { talk.close(); }
});

test("sending and answering survive a failed reading followed by a good one", async () => {
  const fake = machine(snapshot({ run: "run-2", requests: [ASK as never] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    let sent!: () => void;
    let answered!: () => void;
    fake.answerCall("integrated_send", () => new Promise<void>((resolve) => { sent = resolve; }));
    fake.answerCall("integrated_reply", () => new Promise<void>((resolve) => { answered = resolve; }));
    const sending = talk.send("Still sending");
    const answering = talk.reply("ask-1", [["Answer in flight"]]);
    await vi.waitFor(() => expect(answered).toBeDefined());
    fake.answerCall("integrated_history", () => { throw { message: "Timed out" }; });
    await talk.retry();
    expect(words(talk)).toContain("Still sending");
    expect(talk.conversation.open[0].answering).toBe(true);
    fake.answerCall("integrated_history", () => structuredClone(HISTORY));
    await talk.retry();
    expect(words(talk)).toContain("Still sending");
    expect(talk.conversation.open[0].answering).toBe(true);
    sent(); answered();
    await Promise.all([sending, answering]);
    expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(1);
    expect(fake.calls.filter((call) => call.method === "integrated_reply")).toHaveLength(1);
  } finally { talk.close(); }
});

test("a photo still in the outbox is not also counted from the thread", async () => {
  const fake = machine(snapshot({}));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    fake.answerCall("integrated_send", () => null);
    const image = (data: string) => [{ mediaType: "image/png", data }];
    await talk.send("", image("AAAA"));
    const outbox = outboxOf(MACHINE, TOKEN);
    talk.conversation.messages[outbox.unsent[0].id].placed = true;
    await talk.send("", image("BBBB"));
    expect(outbox.unsent.map(message => message.alike)).toEqual([0, 0]);
    outbox.heard({ type: "turnStarted", messages: [outbox.unsent[0].id] } as never);
    expect(outbox.unsent.map(message => message.alike)).toEqual([1]);
  } finally { talk.close(); }
});

test("take back leaves oversized images on the computer so other drafts can save", async () => {
  const image = { mediaType: "image/png", data: "A".repeat(3 * 1024 * 1024) };
  const receipt = { ...said("large", "See these", "queued"), images: [image, image, image] };
  const fake = machine(snapshot({ messages: [receipt] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    await talk.takeBack(talk.conversation.messages.large);
    expect(fake.calls.some(call => call.method === "integrated_withdraw")).toBe(false);
    expect(talk.answerNotice).toContain("image limit");
    expect(talk.conversation.messages.large.images).toHaveLength(3);
    outboxOf(MACHINE, "another").text = "still saved";
    const saved = savedOutboxes();
    expect(saved).toContain("still saved");
    expect(saved.length).toBeLessThan(8 * 1024 * 1024);
  } finally { talk.close(); }
});

test.each([undefined, null, { kind: "plugin" as const, name: "Calendar" }])("take back preserves the composer for a plugin: %j", async (sender) => {
  const fake = machine(snapshot({ messages: [{ ...said("authored", "same words", "queued"), ...(sender === undefined ? {} : { sender }) }] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    const box = outboxOf(MACHINE, TOKEN);
    box.draft("draft already here", []);
    await talk.takeBack(talk.conversation.messages.authored);
    expect(box.text).toBe(sender ? "draft already here" : "same words\ndraft already here");
  } finally { talk.close(); }
});

for (const state of ["hidden", "disconnected"] as const) {
  test(`returning from ${state} resets a long retry delay`, async () => {
    vi.useFakeTimers();
    const fake = machine();
    const talk = new Talk(fake.phone, MACHINE, TOKEN);
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
    const active = (yes: boolean) => {
      if (state === "hidden") {
        visibility.mockReturnValue(yes ? "visible" : "hidden");
        document.dispatchEvent(new Event("visibilitychange"));
      } else fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: MACHINE, follows: yes ? "held" : "away" } as never] });
    };
    try {
      await talk.open();
      fake.answerCall("integrated_history", () => { throw { message: "connection closed" }; });
      await talk.retry();
      await vi.advanceTimersByTimeAsync(63_000);
      active(false);
      active(true);
      await vi.advanceTimersByTimeAsync(0);
      const calls = fake.calls.length;
      await vi.advanceTimersByTimeAsync(1000);
      expect(fake.calls.length).toBeGreaterThan(calls);
    } finally { talk.close(); visibility.mockRestore(); vi.useRealTimers(); }
  });
}

test("a first read interrupted by disconnection waits calmly and opens on return", async () => {
  vi.useFakeTimers();
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  vi.mocked(fake.phone.conversationFollow).mockImplementationOnce(async () => {
    fake.setSessions({ inAccount: true, relay: { state: "connecting" }, sessions: [], machines: [] });
    throw { message: "connection closed" };
  });
  try {
    await talk.open();
    expect(talk.phase).toBe("reading");
    expect(talk.why).toBeNull();
    fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: MACHINE, follows: "held" } as never] });
    await vi.advanceTimersByTimeAsync(0);
    expect(talk.phase).toBe("open");
    expect(words(talk)).toContain("Three files.");
  } finally { talk.close(); vi.useRealTimers(); }
});


test("opening while the known machine is away waits for it without a failed call", async () => {
  const { following } = await import("../../src/sessions.svelte");
  const fake = machine();
  following.list = { inAccount: true, relay: { state: "connecting" }, sessions: [], machines: [] };
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    expect(fake.phone.conversationFollow).not.toHaveBeenCalled();
    expect(fake.calls).toEqual([]);
    expect(talk.phase).toBe("reading");
    expect(talk.why).toBeNull();
    fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: MACHINE, follows: "held" } as never] });
    await vi.waitFor(() => expect(talk.phase).toBe("open"));
  } finally { talk.close(); following.list = null; }
});

for (const changed of ["same", "run", "instance"] as const) {
  for (const history of ["empty", "missing"] as const) {
    test(`${history} history after ${changed} identity keeps the displayed conversation until a full read`, async () => {
      vi.useFakeTimers();
      const fake = machine(snapshot({ instance: "boot-a", run: "run-a" }));
      const talk = new Talk(fake.phone, MACHINE, TOKEN);
      try {
        await talk.open();
        const shown = talk.conversation;
        fake.setRun(snapshot({ instance: changed === "instance" ? "boot-b" : "boot-a", run: changed === "run" ? "run-b" : "run-a" }));
        fake.answerCall("integrated_history", () => history === "empty" ? { items: [], cut: false } : null);
        await talk.retry();
        expect(talk.conversation).toBe(shown);
        expect(words(talk)).toContain("Three files.");
        fake.answerCall("integrated_history", () => ({ items: [{ at: 2000, event: said("full", "A complete replacement") }], cut: false }));
        await vi.advanceTimersByTimeAsync(1000);
        expect(words(talk)).toEqual(["A complete replacement"]);
      } finally { talk.close(); vi.useRealTimers(); }
    });
  }
}

test("recreating a closed follow of the same session keeps its displayed thread until history returns", async () => {
  const fake = machine();
  const talk = talkFor(fake.phone, MACHINE, TOKEN);
  await vi.waitFor(() => expect(talk.phase).toBe("open"));
  talk.close();
  fake.answerCall("integrated_history", () => { throw { message: "connection closed" }; });
  const next = talkFor(fake.phone, MACHINE, TOKEN);
  await vi.waitFor(() => expect(next.catchingUp).toBe(true));
  expect(words(next)).toContain("Three files.");
  expect(next.phase).toBe("open");
});

test("a complete history waits for its snapshot before replacing the thread", async () => {
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    const shown = talk.conversation;
    let release!: (value: IntegratedSnapshot) => void;
    fake.answerCall("integrated_snapshot", () => new Promise<IntegratedSnapshot>((resolve) => { release = resolve; }));
    fake.answerCall("integrated_history", () => ({ cut: false, items: [{ at: 2, event: said("full", "Complete read") }] }));
    const reading = talk.retry();
    await vi.waitFor(() => expect(release).toBeTypeOf("function"));
    expect(talk.conversation).toBe(shown);
    expect(words(talk)).toContain("Three files.");
    release(snapshot());
    await reading;
    expect(words(talk)).toEqual(["Complete read"]);
  } finally { talk.close(); }
});

test("a first empty conversation can still open without retries", async () => {
  vi.useFakeTimers();
  const fake = machine();
  fake.answerCall("integrated_history", () => ({ items: [], cut: false }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    expect(talk.phase).toBe("open");
    expect(words(talk)).toEqual([]);
    const calls = fake.calls.length;
    await vi.advanceTimersByTimeAsync(120_000);
    expect(fake.calls).toHaveLength(calls);
  } finally { talk.close(); vi.useRealTimers(); }
});

test("a replacement follow waits for the old unfollow before following the same session", async () => {
  const fake = machine();
  const first = talkFor(fake.phone, MACHINE, TOKEN);
  await vi.waitFor(() => expect(first.phase).toBe("open"));
  let release!: () => void;
  vi.mocked(fake.phone.conversationUnfollow).mockImplementationOnce(() => new Promise<void>((done) => { release = done; }));
  first.close();
  const calls = vi.mocked(fake.phone.conversationFollow).mock.calls.length;
  const next = talkFor(fake.phone, MACHINE, TOKEN);
  await settle();
  try {
    expect(fake.phone.conversationFollow).toHaveBeenCalledTimes(calls);
  } finally { release(); }
  await vi.waitFor(() => expect(fake.phone.conversationFollow).toHaveBeenCalledTimes(calls + 1));
  expect(words(next)).toContain("Three files.");
});

test("held questions belong to one process and run and a repeated tap sends one marked answer", async () => {
  const fake = machine(snapshot({ run: "run", instance: "instance" }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  const start = question(TOKEN, "conduct-start");
  const round = question(TOKEN, "conduct-round", "round");
  const row = session(TOKEN, "Planner", { machine: MACHINE, run: "run", instance: "instance", conduct: [start, round] });
  talk.syncConduct({ ...row, instance: "restart" });
  talk.syncConduct({ ...row, run: "restart" });
  expect(talk.conversation.open).toHaveLength(0);
  talk.syncConduct(row);
  talk.syncConduct(row);
  expect(talk.conversation.open).toHaveLength(2);
  talk.syncConduct({ ...row, conduct: [round] });
  await talk.answer(start.request, "allow");
  await Promise.all([talk.answer(round.request, "deny"), talk.answer(round.request, "allow")]);
  const answers = fake.calls.filter(call => call.method === "integrated_answer");
  expect(answers.map(call => call.params)).toMatchObject([{ request: round.request, mark: round.mark, choice: "deny" }]);
  talk.syncConduct({ ...row, conduct: [] });
  expect(talk.conversation.open).toHaveLength(0);
  talk.close();
});

test("an uncertain start answer checks the held question and never repeats it", async () => {
  const { following } = await import("../../src/sessions.svelte");
  const fake = machine(snapshot({ run: "run", instance: "instance" }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  const start = question(TOKEN, "conduct-start");
  const row = session(TOKEN, "Planner", { machine: MACHINE, run: "run", instance: "instance", conduct: [start] });
  try {
    await talk.open();
    following.list = { inAccount: true, relay: { state: "connected" }, sessions: [row], machines: [{ device: MACHINE, follows: "held" } as never] };
    talk.syncConduct(row);
    fake.answerCall("integrated_answer", () => { throw { message: "closed", unsure: true }; });
    await talk.answer(start.request, "allow");
    await vi.waitFor(() => expect(talk.answerNotice).toContain("did not get there"));
    expect(fake.calls.filter(call => call.method === "integrated_answer")).toHaveLength(1);
  } finally { talk.close(); following.list = null; }
});

test("presentations heard during a history read survive an offline restart", async () => {
  const { following } = await import("../../src/sessions.svelte");
  const fake = machine(null);
  following.list = { inAccount: true, relay: { state: "connected" }, sessions: [],
    machines: [listedMachine(MACHINE, "Studio", { phonePresentations: true })] };
  let saved: import("../../src/historyParts").ReadHistory | null = null;
  fake.phone.historyCache = async (_, __, history) => {
    if (history) saved = structuredClone(history);
    return saved;
  };
  fake.answerCall("integrated_history", () => {
    for (const event of turn(true)) fake.tellItem({ event: { ...event, id: "run" } });
    return { ...HISTORY, presentations: [] };
  });
  fake.answerCall("phone_presentations", () => journal);
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    await vi.waitFor(() => expect(talk.presented.size).toBe(2));
    await talk.close();
    following.list = { ...following.list, machines: [] };
    const offline = new Talk(fake.phone, MACHINE, TOKEN);
    try {
      await offline.open();
      expect([...offline.presented.values()]).toEqual(journal);
    } finally { await offline.close(); }
  } finally { await talk.close(); following.list = null; }
});

test("a pending journal read cannot erase a newer card from complete history", async () => {
  const fake = machine(null);
  const items = turn(false).map(event => ({ at: 1, event }));
  let release!: () => void;
  fake.answerCall("phone_presentations", () => new Promise(done => { release = () => done([]); }));
  fake.answerCall("integrated_history", () => ({ ...HISTORY, earlierPresentations: true, presentations: [] }));
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  fake.answerCall("integrated_history", () => ({ items, cut: false, presentations: journal }));
  fake.tellItem({ again: "missed" });
  await vi.waitFor(() => expect(talk.presented.get("0")).toEqual(journal[0]));
  release();
  await settle();
  expect(talk.presented.get("0")).toEqual(journal[0]);
  talk.close();
});

test("late history cannot replace a completed presentation refresh", async () => {
  const fake = machine();
  const part = { ids: ["a","b","c","d"], before:true, after:false, missing:false, shortened:false };
  const rows = [{id:"latest",at:1,caption:null,files:[]}];
  let release!: () => void;
  let refresh!: () => void;
  fake.answerCall("integrated_history", params => (params.part as {before?: string}).before
    ? new Promise(done => { release = () => done({items:[],cut:false,presentations:[],part:{...part,ids:[],before:false}}); })
    : {...HISTORY,part,earlierPresentations:true});
  fake.answerCall("phone_presentations", () => new Promise(done => {refresh = () => done(rows);}));
  const talk = new Talk(fake.phone,MACHINE,TOKEN);
  await talk.open();
  const earlier = talk.earlier();
  await settle();
  refresh();
  await settle();
  expect(talk.presentations).toEqual(rows);
  release();
  await earlier;
  expect(talk.presentations).toEqual(rows);
});

it.each(["take", "put"])("keeps the briefing out of the draft on %s back", async (action) => {
  const { GOING_ON_HEAD, GOING_ON_END } = await import("../../../src/lib/instructions");
  const fake = machine();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  await talk.send("Keep this text");
  const message = Object.values(talk.conversation.messages).find((m) => m.text === "Keep this text")!;
  message.text = `${GOING_ON_HEAD}\nNotes\n${GOING_ON_END}\n\nKeep this text`;
  if (action === "put") talk.putBack(message);
  else {
    fake.answerCall("integrated_withdraw", () => {
      fake.tellItem({ event: { type: "message", id: "run", message: message.id, state: "withdrawn", error: null, text: null, images: [] } });
    });
    await talk.takeBack(message);
  }
  expect(outboxOf(MACHINE, TOKEN).text).toBe("Keep this text");
});

test("a missed subagent presentation is read on catch-up without a capability on the list", async () => {
  const fake = machine(null);
  fake.answerCall("phone_presentations", () => [images]);
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    for (const { event } of pictures("nested")) fake.tellItem({ event: { ...event, id: "run" } }, true);
    await talk.catchUp();
    await vi.waitFor(() => expect(talk.presentations).toEqual([images]));
    expect(talk.presented.size).toBe(0);
  } finally { await talk.close(); }
});

test("a failed live journal read retries on reconnect even without another event", async () => {
  const fake = machine(null);
  const list = (online: boolean) => ({ inAccount: true, relay: { state: "connected" as const }, sessions: [],
    machines: [listedMachine(MACHINE, "Studio", { follows: online ? "held" : "away", phonePresentations: online })] });
  fake.setSessions(list(true));
  fake.answerCall("integrated_history", () => ({ ...HISTORY, presentations: [] }));
  fake.answerCall("phone_presentations", () => { throw Error("offline"); });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    fake.setSessions(list(false));
    for (const { event } of pictures("direct")) fake.tellItem({ event: { ...event, id: "run" } });
    await vi.waitFor(() => expect(fake.calls.some(call => call.method === "phone_presentations")).toBe(true));
    fake.answerCall("phone_presentations", () => [images]);
    fake.setSessions(list(true));
    await vi.waitFor(() => expect(talk.presented.get("pictures-call")).toEqual(images));
  } finally { await talk.close(); }
});

test("an earlier part replaces the timed card with its scoped call exactly once", async () => {
  const fake = machine(null);
  const part = { head: "now", after: false, missing: false, shortened: false };
  const old = pictures("direct").map(item => ({ ...item, scope: "old" }));
  fake.answerCall("integrated_history", params => (params.part as {before?: string}).before
    ? { items: old, cut: false, presentations: [images], part: { ...part, before: false, ids: old.map((_,i) => "old" + i) } }
    : { items: [{ at: images.at + 100, event: said("next", "Next"), scope: "now" }], cut: true,
        presentations: [images], part: { ...part, before: true, ids: ["new"] } });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    expect(talk.presentations).toEqual([images]);
    expect(talk.presented.size).toBe(0);
    await talk.earlier();
    expect([...talk.presented]).toEqual([["old:pictures-call", images]]);
  } finally { await talk.close(); }
});

test("a turn without a tool event still reads its journal and keeps it through a reread without descriptions", async () => {
  const fake = machine(null);
  fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [],
    machines: [listedMachine(MACHINE, "Studio", { phonePresentations: true })] });
  fake.answerCall("integrated_history", () => ({ ...HISTORY, presentations: [] }));
  fake.answerCall("phone_presentations", () => [images]);
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    for (const { event } of pictures("absent")) fake.tellItem({ event: { ...event, id: "run" } });
    await vi.waitFor(() => expect(talk.presentations).toEqual([images]));
    fake.answerCall("integrated_history", () => ({ items: pictures("changed"), cut: false }));
    fake.answerCall("phone_presentations", () => { throw Error("offline"); });
    await talk.retry();
    expect(talk.presentations).toEqual([images]);
    expect(talk.presented.size).toBe(0);
  } finally { await talk.close(); }
});

test("a live step takes its existing card even if the journal cannot be read again", async () => {
  const fake = machine(null);
  fake.answerCall("integrated_history", () => ({ ...HISTORY, presentations: [images] }));
  fake.answerCall("phone_presentations", () => { throw Error("offline"); });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    expect(talk.presented.size).toBe(0);
    for (const { event } of pictures("direct")) fake.tellItem({ event: { ...event, id: "run" } });
    expect([...talk.presented]).toEqual([["pictures-call", images]]);
  } finally { await talk.close(); }
});

test("a journal event crossing history stays beside earlier rows and follows its call without polling", async () => {
  const fake = machine(null);
  fake.enablePresentationEvents();
  const row = { ...images, call: "pictures-call" };
  const earlier = { ...images, at: images.at - 1, id: "earlier", call: null };
  fake.answerCall("integrated_history", () => {
    fake.tellItem({ presentation: row });
    return { ...HISTORY, presentations: [earlier] };
  });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    expect(talk.presentations).toEqual([earlier, row]);
    fake.tellItem({ presentation: row }, true);
    for (const { event } of pictures("changed")) fake.tellItem({ event: { ...event, id: "run" } }, true);
    await talk.catchUp();
    expect(talk.presentations).toEqual([earlier, row]);
    expect([...talk.presented]).toEqual([["pictures-call", row]]);
    expect(fake.calls.some(call => call.method === "phone_presentations")).toBe(false);
  } finally { await talk.close(); }
});

test("a pending journal subscription leaves history open and a refusal falls back to asking for rows", async () => {
  const fake = machine(null);
  fake.enablePresentationEvents();
  let refuse!: () => void;
  fake.answerCall("phone_presentation_follow", () => new Promise((_, reject) => {
    refuse = () => reject(Error("unavailable"));
  }));
  fake.answerCall("phone_presentations", () => [images]);
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    expect(talk.phase).toBe("open");
    expect(words(talk)).toContain("Three files.");
    refuse();
    await vi.waitFor(() => expect(talk.presentations).toEqual([images]));
  } finally { await talk.close(); }
});

test("resuming a complete replay renews only the journal at the latest id", async () => {
  const fake = machine(null);
  fake.enablePresentationEvents();
  fake.answerCall("integrated_history", () => ({ ...HISTORY, presentations: [images] }));
  const next = { ...images, id: "next", at: images.at + 1 };
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    fake.calls.length = 0;
    fake.answerCall("phone_presentation_follow", () => [next]);
    fake.tellItem({ again: "journal" });
    await vi.waitFor(() => expect(talk.presentations).toEqual([images, next]));
    fake.answerCall("phone_presentation_follow", () => []);
    fake.tellItem({ again: "journal" });
    await settle();
    expect(fake.calls.map(c => [c.method, c.params.after])).toEqual([
      ["phone_presentation_follow", images.id], ["phone_presentation_follow", next.id],
    ]);
  } finally { await talk.close(); }
});

test("older computers get one check across quiet turns and another for a possible presentation", async () => {
  const fake = machine(null);
  fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [],
    machines: [listedMachine(MACHINE, "Studio", { phonePresentations: true })] });
  fake.answerCall("integrated_history", () => ({ ...HISTORY, presentations: [] }));
  fake.answerCall("phone_presentations", () => []);
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    for (const shape of ["absent", "absent", "absent", "changed"] as const) {
      for (const { event } of pictures(shape)) fake.tellItem({ event: { ...event, id: "run" } });
    }
    await settle();
    expect(fake.calls.filter(c => c.method === "phone_presentations")).toHaveLength(2);
  } finally { await talk.close(); }
});

test("paging back keeps the live clock while accepting updated journal details", async () => {
  const fake = machine(null);
  fake.enablePresentationEvents();
  const part = { after: false, missing: false, shortened: false };
  const row = { ...images, at: Date.now() - 300000, call: null };
  fake.answerCall("integrated_history", params => (params.part as { before?: string }).before
    ? { items: [{ at: 100, event: said("old", "Earlier") }], cut: false,
        presentations: [{ ...row, caption: "Updated" }], part: { ...part, before: false, ids: ["old"] } }
    : { ...HISTORY, presentations: [], part: { ...part, before: true, ids: HISTORY.items.map((_, i) => String(i)) } });
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  try {
    await talk.open();
    fake.tellItem({ event: { type: "turnStarted", messages: [], id: "run" } });
    fake.tellItem({ presentation: row });
    const liveAt = talk.presentations[0].liveAt;
    expect(liveAt).toBeGreaterThan(row.at);
    await talk.earlier();
    expect(talk.presentations).toEqual([{ ...row, caption: "Updated", liveAt }]);
  } finally { await talk.close(); }
});

test("replayed messages precede journal renewal and a delayed reply keeps the replay time", async () => {
  const fake = machine(null);
  fake.enablePresentationEvents();
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  const clock = vi.spyOn(Date, "now");
  try {
    await talk.open();
    const at = Date.now();
    clock.mockReturnValue(at);
    const row = { ...images, at: at - 300000, call: "pictures-call" };
    let release!: () => void;
    let seen: string[] = [];
    fake.answerCall("phone_presentation_follow", () => {
      seen = words(talk);
      return new Promise(resolve => { release = () => resolve([row]); });
    });
    fake.tellItem({ event: { ...said("ask", "Show pictures"), id: "run" } }, true);
    fake.tellItem({ event: { type: "turnStarted", messages: ["ask"], id: "run" } }, true);
    for (const { event } of pictures("nested").slice(1)) fake.tellItem({ event: { ...event, id: "run" } }, true);
    fake.tellItem({ again: "journal" }, true);
    await talk.catchUp();
    expect(seen).toContain("Pictures ready.");
    expect(talk.presentations).toHaveLength(0);
    clock.mockReturnValue(at + 10000);
    fake.tellItem({ event: { type: "turnStarted", messages: [], id: "run" } });
    release();
    await settle();
    expect(talk.presentations).toEqual([{ ...row, liveAt: at }]);
    expect(talk.presented.size).toBe(0);
  } finally { clock.mockRestore(); await talk.close(); }
});

test("the first draw reports only elapsed times and never reports a second draw", async () => {
  const fake = machine();
  const report = vi.fn().mockResolvedValue(undefined);
  fake.phone.conversationDrawn = report;
  const talk = new Talk(fake.phone, MACHINE, TOKEN);
  await talk.open();
  talk.drawn();
  talk.drawn();
  expect(report).toHaveBeenCalledTimes(1);
  expect(report).toHaveBeenCalledWith({
    drawn: expect.any(Number), cache: expect.any(Number), follow: expect.any(Number),
    snapshot: expect.any(Number), history: expect.any(Number),
  });
  await talk.close();
});
