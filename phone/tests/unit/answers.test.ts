import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { question } from "../conduct";
import { session } from "../lists";
import { labelOf } from "../../src/answers.svelte";
import { clearOutboxes, followOutgoing, outboxOf } from "../../src/outbox.svelte";
import { lock } from "../../src/gate.svelte";
import { Talk } from "../../src/talk.svelte";
import { AWAY, type MailAsk, type MailOrphan, type MailStand, type MailState, type SessionsList } from "../../src/phone";
import { fakePhone } from "./fakePhone";

const HERE: SessionsList = { inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] };
const GONE: SessionsList = { ...HERE, machines: [{ ...HERE.machines[0], state: "asleep", follows: "synced" }] };
const ASK = { type: "permissionAsked", request: "r1", mark: "mark-1", call: null, parent: null, tool: "Bash", description: null, input: { command: "cargo test" }, path: null, truncated: false, readsOnly: false,
  choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: true }] };
const QUESTION = { type: "questionAsked", request: "q1", mark: "mark-q", call: null, parent: null, questions: [{ question: "Which?", header: null, multiple: true, secret: false, other: true, options: [{ label: "Host" }, { label: "Relay" }] }] };
const SECRET = { ...QUESTION, questions: [{ ...QUESTION.questions[0], secret: true, options: [] }] };
const OVER = "the agent is not waiting on that request any more";
const box = () => outboxOf("m", "s");
const settle = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const stops: (() => void)[] = [];

beforeEach(() => { vi.useFakeTimers(); clearOutboxes(); });
afterEach(() => { for (const stop of stops.splice(0)) stop(); clearOutboxes(); lock.state = "starting"; vi.useRealTimers(); });

/** A computer whose session waits on `requests`, and the account. */
async function world(requests: unknown[] = [ASK]) {
  const fake = fakePhone();
  fake.setSessions(HERE);
  const held: Record<string, MailStand> = {};
  const files = new Map<string, MailOrphan>();
  const asks: MailAsk[] = [];
  let words: string | null = null;
  const it = {
    fake, held, files, asks, requests, on: true,
    fails: null as MailState | null,
    /** The phone's disk takes nothing. */
    full: false,
    /** What the computer says became of an answer. */
    states: {} as Record<string, string>,
    /** What it answers one that comes straight with. */
    direct: null as null | (() => unknown),
    words: () => words,
    kept: () => JSON.parse(words!).boxes.find((each: { token: string }) => each.token === "s"),
    seals: () => asks.flatMap((ask) => ask.ask === "seal" ? [ask] : []),
    straight: () => fake.calls.filter(({ method }) => method === "integrated_answer" || method === "integrated_reply"),
  };
  fake.phone.mail = async (ask) => {
    asks.push(ask);
    switch (ask.ask) {
      case "leaves": return it.on;
      case "seal":
        if (!it.on) return null;
        files.set(ask.message, { machine: ask.machine, token: ask.token, message: ask.message, text: ask.text, from: "phone", written: 7, answer: ask.answer ?? null });
        return { from: "phone", written: 7 };
      case "deposit": return it.fails ?? (held[ask.message] ??= { state: "waiting", sessionGone: false }).state;
      case "takeBack":
        if (it.fails) return it.fails;
        if (!held[ask.message] || held[ask.message].state === "waiting") held[ask.message] = { state: "taken-back", sessionGone: false };
        return held[ask.message].state;
      case "stands": return Object.fromEntries(ask.messages.filter((id) => held[id]).map((id) => [id, held[id]]));
      case "sealed": return ask.messages.filter((id) => files.has(id));
      case "forget": for (const id of ask.messages) files.delete(id); return null;
      case "orphans": return [...files.values()].filter(({ message }) => !ask.messages.includes(message));
      default: return {};
    }
  };
  fake.phone.outgoing = async (next) => { if (next === undefined) return words; if (it.full) throw new Error("no room"); words = next; return null; };
  fake.answerCall("integrated_snapshot", () => ({ run: "r", instance: "i", state: "asking", turn: true, settings: {}, efforts: [], ready: null, limits: null, messages: [], requests: it.requests }));
  fake.answerCall("integrated_history", () => ({ cut: false, items: [] }));
  fake.answerCall("integrated_taken", () => ({ states: it.states }));
  for (const method of ["integrated_answer", "integrated_reply"] as const) fake.answerCall(method, () => it.direct?.() ?? null);
  const follow = async () => { stops.push(followOutgoing(fake.phone, () => null)); await settle(); };
  const open = async () => { const talk = new Talk(fake.phone, "m", "s"); stops.push(() => void talk.close()); void talk.open(); await settle(); return talk; };
  await follow();
  return Object.assign(it, {
    open,
    async away() { fake.setSessions(GONE); await settle(); },
    async back() { fake.setSessions(HERE); await settle(); },
    /** The app ends and opens again. */
    async reopen(at?: string | null) {
      await settle(400);
      const last = at === undefined ? words : at;
      for (const stop of stops.splice(0)) stop();
      clearOutboxes();
      await settle();
      words = last;
      asks.length = 0;
      await follow();
    },
  });
}

test("with the computer away an answer waits in the account, naming the request it is for", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  void talk.answer("r1", "deny", "Not yet");
  await settle();
  const [answer] = box().answers.list;
  expect(it.seals()).toMatchObject([{ message: answer.id, text: "", after: null, answer: { request: "r1", run: "r", instance: "i", asked: "mark-1", choice: "deny", message: "Not yet" } }]);
  expect(it.held[answer.id].state).toBe("waiting");
  expect(box().answers.standing(answer)).toEqual({ at: "account", take: true });
  expect(it.straight()).toEqual([]);
  expect(box().unsent).toEqual([]);
});

test("the answer is on the disk before it is sealed", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  const mail = it.fake.phone.mail!;
  let kept: unknown;
  it.fake.phone.mail = async (ask) => { if (ask.ask === "seal") kept = it.kept().answers; return mail(ask); };
  void talk.answer("r1", "allow");
  await settle();
  expect(kept).toMatchObject([{ request: "r1", mark: "mark-1", given: { choice: "allow" } }]);
});

test("connected it goes straight there too, under the same id, and is given once", async () => {
  const it = await world();
  const talk = await it.open();
  void talk.answer("r1", "allow");
  void talk.answer("r1", "deny");
  await settle();
  expect(it.straight()).toHaveLength(1);
  const { params } = it.straight()[0];
  expect(params).toMatchObject({ choice: "allow", request: "r1", run: "r", instance: "i", mark: "mark-1", signed: { from: "phone", written: 7 } });
  expect(it.seals().map(({ message }) => message)).toEqual([params.answer]);
  expect(box().answers.list).toEqual([]);
  expect(talk.conversation.open[0].answering).toBe(true);
  it.fake.tellItem({ event: { id: "r", type: "answered", request: "r1", choice: "allow", answers: null, message: null } });
  await settle();
  expect(talk.conversation.open).toEqual([]);
  expect(box().answers.unused).toEqual([]);
  expect(it.files.size).toBe(0);
});

test("a request without a mark is answered only straight", async () => {
  const it = await world([{ ...ASK, mark: undefined }]);
  const talk = await it.open();
  await talk.answer("r1", "allow");
  expect(it.straight()).toHaveLength(1);
  expect(it.straight()[0].params).not.toHaveProperty("answer");
  expect(it.straight()[0].params).not.toHaveProperty("mark");
  expect(it.seals()).toEqual([]);
});

test("a secret answer is never sealed nor kept, and declining one may wait", async () => {
  const it = await world([SECRET]);
  const talk = await it.open();
  await talk.reply("q1", [["hunter2"]]);
  await settle(1000);
  expect(it.straight()).toMatchObject([{ params: { request: "q1", run: "r", instance: "i", mark: "mark-q" } }]);
  expect(it.seals()).toEqual([]);
  expect(it.words() ?? "").not.toContain("hunter2");
  clearOutboxes();
  const other = await world([SECRET]);
  const again = await other.open();
  await other.away();
  void again.reply("q1", [["hunter2"]]);
  await settle(1000);
  expect(again.reconnectingRequest).not.toBeNull();
  expect(other.seals()).toEqual([]);
  expect(other.words() ?? "").not.toContain("hunter2");
  void again.reply("q1", null);
  await settle();
  expect(other.seals()).toMatchObject([{ answer: { answers: null } }]);
});

test("an account that takes no answer leaves only the straight way", async () => {
  const it = await world();
  const talk = await it.open();
  it.on = false;
  void talk.answer("r1", "allow");
  await vi.waitFor(() => expect(it.straight()).toHaveLength(1));
  expect(it.straight()[0].params).not.toHaveProperty("answer");
  expect(it.straight()[0].params).toMatchObject({ request: "r1", run: "r", instance: "i", mark: "mark-1" });
  expect(box().answers.list).toEqual([]);
});

test("an answer that can't be sealed goes to no request put since, whatever its id", async () => {
  for (const put of ["mark", "run", "instance"]) {
    const it = await world();
    const talk = await it.open();
    const mail = it.fake.phone.mail!;
    let fail = () => {};
    it.fake.phone.mail = (ask) => ask.ask === "seal" ? new Promise((_, reject) => { fail = () => reject(new Error("no room")); }) : mail(ask);
    void talk.answer("r1", "deny", "Not that one");
    await settle();
    if (put === "mark") it.fake.tellItem({ event: { ...ASK, id: "r", mark: "mark-2", input: { command: "rm -r build" } } as never });
    else talk[put as "run" | "instance"] = "other";
    fail();
    await settle();
    expect(it.straight(), put).toEqual([]);
    expect(box().answers.list, put).toEqual([]);
    expect(box().answers.unused, put).toMatchObject([{ why: "late" }]);
    expect(box().text, put).toBe("Not that one");
    clearOutboxes();
  }
});

test("an answer whose request was over is said quietly, and its words are the user's again", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  void talk.answer("r1", "deny", "Run it on CI");
  await settle();
  const [{ id }] = box().answers.list;
  it.held[id] = { state: "refused", sessionGone: false, requestOver: true };
  await box().look();
  await settle();
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toEqual([{ id, label: "Don't allow", why: "late" }]);
  expect(box().text).toBe("Run it on CI");
  expect(talk.conversation.open).toEqual([]);
  await it.reopen();
  expect(box().answers.unused).toHaveLength(1);
  box().answers.seen();
  expect(box().answers.unused).toEqual([]);
});

test("an answer refused straight since the request was over is said to be late", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => { it.requests = []; throw { message: OVER, refused: true }; };
  void talk.answer("r1", "allow");
  await settle();
  expect(box().answers.unused).toMatchObject([{ label: "Allow once", why: "late" }]);
  expect(talk.conversation.open).toEqual([]);
});

test("another answer of the same request makes this one late, unless the computer used it", async () => {
  for (const [state, choice] of [[undefined, "deny"], [undefined, "allow"], ["given", "allow"]]) {
    const it = await world();
    const talk = await it.open();
    it.direct = () => new Promise(() => {});
    void talk.answer("r1", "allow");
    await settle();
    if (state) it.states[box().answers.list[0].id] = state;
    it.fake.tellItem({ event: { id: "r", type: "answered", request: "r1", choice, answers: null, message: null } as never });
    await settle();
    expect(box().answers.list).toEqual([]);
    // Another device may have picked the same.
    expect(box().answers.unused).toHaveLength(state ? 0 : 1);
    clearOutboxes();
  }
});

test("a request put again takes a new answer, and the old one is not used for it", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  void talk.answer("r1", "allow");
  await settle();
  it.requests = [{ ...ASK, mark: "mark-2", input: { command: "rm -r build" } }];
  await it.back();
  await talk.retry();
  await settle();
  expect(box().answers.unused).toMatchObject([{ why: "late" }]);
  expect(talk.conversation.open).toMatchObject([{ answering: false, asked: { mark: "mark-2" } }]);
  expect(it.straight()).toEqual([]);
});

test("a request put again while its answer is on the way takes a new one", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => new Promise(() => {});
  void talk.answer("r1", "allow");
  await settle();
  it.fake.tellItem({ event: { ...ASK, id: "r", mark: "mark-2" } as never });
  await settle();
  expect(box().answers.unused).toMatchObject([{ why: "late" }]);
  expect(talk.conversation.open).toMatchObject([{ answering: false, asked: { mark: "mark-2" } }]);
});

test("the computer's return settles an answer it used while the phone was away from it", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  void talk.answer("r1", "allow");
  await settle();
  it.states[box().answers.list[0].id] = "given";
  it.requests = [];
  await it.back();
  await talk.retry();
  await settle();
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toEqual([]);
});

test("an answer the account was not reached for goes straight once the computer is back", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  it.fails = "offline";
  void talk.answer("r1", "allow");
  await settle(6000);
  expect(box().answers.standing(box().answers.list[0])).toEqual({ at: "offline", take: true });
  const [{ id }] = box().answers.list;
  await it.back();
  await settle(100);
  expect(it.straight()).toMatchObject([{ params: { answer: id } }]);
  expect(box().answers.list).toEqual([]);
});

test("an answer whose reply was lost is asked for and not said to have failed", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => { it.states[box().answers.list[0].id] = "given"; throw { message: "the connection closed", unsure: true }; };
  void talk.answer("r1", "allow");
  await settle(2100);
  expect(it.straight()).toHaveLength(1);
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toEqual([]);
});

test("an answer its computer may have had before it was removed is not said to be not used", async () => {
  for (const how of ["looked", "taken back"]) {
    const it = await world();
    const talk = await it.open();
    await it.away();
    void talk.answer("r1", "allow");
    await settle();
    const [answer] = box().answers.list;
    delete it.held[answer.id];
    it.fails = "computer-gone-unsure";
    if (how === "taken back") box().answers.change(answer.id);
    await settle(20_000);
    expect(box().answers.list, how).toEqual([]);
    expect(box().answers.unused, how).toMatchObject([{ id: answer.id, why: "unknown", gone: true }]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("one the computer can't tell of is said so", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => { throw { message: "Chord can't tell whether that answer was used", refused: true }; };
  void talk.answer("r1", "allow");
  await settle();
  expect(box().answers.unused).toMatchObject([{ why: "unknown" }]);
});

test("an answer the computer refuses for another reason opens the request again", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => { throw { message: "that choice is not offered", refused: true }; };
  void talk.answer("r1", "deny", "Later");
  await settle();
  expect(talk.conversation.open[0]).toMatchObject({ answering: false, error: "Not sent. that choice is not offered" });
  expect(box().ask(talk.askKey("r1"))?.deny).toBe("Later");
  expect(Object.values(it.held).map(({ state }) => state)).toEqual(["taken-back"]);
});

test("changing an answer opens the request only once the account let go of the first", async () => {
  const it = await world([QUESTION]);
  const talk = await it.open();
  await it.away();
  void talk.reply("q1", [["Host", "And the docs"]]);
  await settle();
  const [{ id }] = box().answers.list;
  it.fails = "offline";
  box().answers.change(id);
  await settle();
  expect(box().answers.standing(box().answers.list[0])).toEqual({ at: "back", take: false });
  expect(talk.conversation.open[0].answering).toBe(true);
  it.fails = null;
  await settle(2100);
  expect(it.held[id].state).toBe("taken-back");
  expect(talk.conversation.open[0].answering).toBe(false);
  expect(box().ask(talk.askKey("q1"))).toMatchObject({ picked: [["Host"]], own: ["And the docs"] });
  void talk.reply("q1", [["Relay"]]);
  await settle();
  expect(box().answers.list).toHaveLength(1);
  expect(box().answers.list[0].id).not.toBe(id);
});

test("one that may be at the computer is taken back there too", async () => {
  for (const used of [false, true]) {
    const it = await world();
    const talk = await it.open();
    it.direct = () => { throw { message: "the connection closed", unsure: true }; };
    void talk.answer("r1", "allow");
    await settle();
    const [{ id }] = box().answers.list;
    it.fake.answerCall("integrated_withdraw", () => { if (used) { it.states[id] = "given"; throw { message: "that answer was used already", refused: true }; } });
    await it.away();
    box().answers.change(id);
    await settle();
    expect(box().answers.standing(box().answers.list[0]).at).toBe("unsure");
    it.fake.setSessions(HERE);
    await settle(8000);
    expect(it.fake.calls.find(({ method }) => method === "integrated_withdraw")?.params).toEqual({ message: id, signed: { from: "phone", written: 7 } });
    expect(box().answers.list).toEqual([]);
    expect(box().answers.unused.map(({ why }) => why)).toEqual(used ? ["used"] : []);
    talk.close();
    clearOutboxes();
  }
});

test("an app closed and opened with the computer away shows the request and can change the answer", async () => {
  const it = await world();
  const first = await it.open();
  await it.away();
  void first.answer("r1", "allow");
  await settle();
  await it.reopen();
  const talk = await it.open();
  expect(talk.conversation.open).toMatchObject([{ request: "r1", answering: true }]);
  expect(it.seals()).toEqual([]);
  box().answers.change(box().answers.list[0].id);
  await settle();
  expect(talk.conversation.open).toMatchObject([{ request: "r1", answering: false }]);
  void talk.answer("r1", "deny");
  await settle();
  expect(it.seals()).toMatchObject([{ answer: { request: "r1", run: "r", instance: "i", asked: "mark-1", choice: "deny" } }]);
});

test("a sealed answer the page lost is no message, and the account gives it to no one", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  await settle(400);
  const before = it.words();
  void talk.answer("r1", "allow");
  await settle();
  const [{ id }] = box().answers.list;
  await it.reopen(before);
  await settle(100);
  expect(box().unsent).toEqual([]);
  expect(box().answers.list).toEqual([]);
  expect(it.held[id].state).toBe("taken-back");
  expect(it.files.size).toBe(0);
});

test("leaving the account forgets the answers", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  void talk.answer("r1", "allow");
  await settle();
  const answers = box().answers;
  clearOutboxes();
  expect(answers.list).toEqual([]);
});

test("a computer that is not reached leaves the answer in the account", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => { throw { message: AWAY }; };
  void talk.answer("r1", "allow");
  await settle();
  expect(box().answers.list).toMatchObject([{ mail: { reached: "account" } }]);
  expect(box().answers.list[0].mail.direct).toBe(false);
});

test("an answer is named by its choice, or by what was answered", () => {
  expect(labelOf({ asked: ASK as never, given: { choice: "allow" } })).toBe("Allow once");
  expect(labelOf({ asked: QUESTION as never, given: { answers: [["Host", "Relay"]] } })).toBe("Host, Relay");
  expect(labelOf({ asked: QUESTION as never, given: { answers: null } })).toBe("Skip");
});

test("a request put again under its id takes an answer of its own, whatever became of the one before", async () => {
  const it = await world([SECRET]);
  const talk = await it.open();
  let refuse = () => {};
  it.direct = () => new Promise((_, reject) => { refuse = () => reject({ message: "that is not an answer", refused: true }); });
  void talk.reply("q1", [["hunter2"]]);
  await vi.waitFor(() => expect(it.straight()).toHaveLength(1));
  it.fake.tellItem({ event: { ...SECRET, id: "r", mark: "mark-r" } as never });
  await settle();
  expect(talk.conversation.open).toMatchObject([{ answering: false, asked: { mark: "mark-r" } }]);
  // How the first ended says nothing of the second.
  refuse();
  await settle();
  expect(talk.conversation.open[0].error).toBeNull();
  it.direct = null;
  void talk.reply("q1", [["correct horse"]]);
  await vi.waitFor(() => expect(it.straight()).toHaveLength(2));
  expect(it.straight()[1].params).toMatchObject({ mark: "mark-r", answers: [["correct horse"]] });
});

test("a lost reply to a request put again since is not laid at the new one", async () => {
  const it = await world([SECRET]);
  const talk = await it.open();
  it.direct = () => { it.requests = [{ ...SECRET, mark: "mark-r" }]; throw { message: "the connection closed", unsure: true }; };
  void talk.reply("q1", [["hunter2"]]);
  await vi.waitFor(() => expect(it.straight()).toHaveLength(1));
  await settle(3000);
  expect(talk.answerNotice).toBe("The request is settled, by this answer or another.");
  expect(talk.conversation.open).toMatchObject([{ answering: false, error: null, asked: { mark: "mark-r" } }]);
});

test("what was begun for a request goes into no other put under its id", async () => {
  const it = await world();
  const talk = await it.open();
  box().keepAsk(talk.askKey("r1"), { deny: "Not in main" });
  it.fake.tellItem({ event: { ...ASK, id: "r", mark: "mark-2" } as never });
  await settle();
  expect(box().ask(talk.askKey("r1"))).toBeNull();
  expect(box().text).toBe("Not in main");
});

test("a refused answer opens the request only once the account let go of it", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => { it.fails = "offline"; throw { message: "that choice is not offered", refused: true }; };
  void talk.answer("r1", "allow");
  await settle();
  const [{ id }] = box().answers.list;
  expect(box().answers.standing(box().answers.list[0])).toEqual({ at: "back", take: false });
  expect(talk.conversation.open[0].answering).toBe(true);
  // Another answer is not taken while the first may still be used.
  void talk.answer("r1", "deny");
  await settle();
  expect(box().answers.list.map((answer) => answer.id)).toEqual([id]);
  // Why is known also after a restart.
  await it.reopen();
  const again = await it.open();
  it.direct = null;
  it.fails = null;
  await settle(2100);
  expect(it.held[id].state).toBe("taken-back");
  expect(it.fake.calls.some(({ method }) => method === "integrated_withdraw")).toBe(true);
  expect(again.conversation.open[0]).toMatchObject({ answering: false, error: "Not sent. that choice is not offered" });
  void again.answer("r1", "deny");
  await settle();
  expect(it.straight().at(-1)?.params).toMatchObject({ choice: "deny" });
  expect(it.straight().at(-1)?.params.answer).not.toBe(id);
});

test("an answer refused here that the account's copy was used of is said to be used", async () => {
  const it = await world();
  const talk = await it.open();
  it.direct = () => {
    const [{ id }] = box().answers.list;
    it.held[id] = { state: "taken", sessionGone: false };
    it.states[id] = "given";
    throw { message: "the agent is busy", refused: true };
  };
  it.fake.answerCall("integrated_withdraw", () => { throw { message: "that answer was used already", refused: true }; });
  void talk.answer("r1", "allow");
  await settle();
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toMatchObject([{ why: "used" }]);
  // The computer tells it answered next.
  expect(talk.conversation.open[0].answering).toBe(true);
});

test("an answer goes straight only once the phone's disk says so", async () => {
  const it = await world();
  const talk = await it.open();
  let kept: unknown;
  it.direct = () => { kept = it.kept().answers; return null; };
  it.full = true;
  void talk.answer("r1", "allow");
  await settle(100);
  expect(it.straight()).toEqual([]);
  // It waits in the account meanwhile, which hands it over.
  expect(box().answers.list).toMatchObject([{ mail: { reached: "account", direct: false } }]);
  clearOutboxes();

  const other = await world();
  const again = await other.open();
  other.direct = () => { kept = other.kept().answers; return null; };
  other.fails = "offline";
  other.full = true;
  void again.answer("r1", "allow");
  await settle(100);
  expect(other.straight()).toEqual([]);
  other.full = false;
  await settle(2100);
  expect(other.straight()).toHaveLength(1);
  expect(kept).toMatchObject([{ mail: { direct: true } }]);
});

test("a take-back is asked for only once the phone's disk says so", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  void talk.answer("r1", "allow");
  await settle(400);
  const [{ id }] = box().answers.list;
  it.full = true;
  box().answers.change(id);
  await settle(100);
  expect(it.asks.some(({ ask }) => ask === "takeBack")).toBe(false);
  expect(talk.conversation.open[0].answering).toBe(true);
  it.full = false;
  await settle(2100);
  expect(it.kept().answers ?? []).toEqual([]);
  expect(it.held[id].state).toBe("taken-back");
  expect(talk.conversation.open[0].answering).toBe(false);
});

test("an answer an app left behind may have gone straight, unless the disk says that it did not", async () => {
  for (const said of [undefined, false]) {
    const it = await world();
    const talk = await it.open();
    await it.away();
    void talk.answer("r1", "allow");
    await settle(400);
    const words = JSON.parse(it.words()!);
    const [answer] = words.boxes[0].answers;
    expect(answer.mail.direct).toBe(false);
    answer.mail.direct = said;
    await it.reopen(JSON.stringify(words));
    box().answers.change(answer.id);
    await settle(100);
    // The account let go of it. Only the computer can say it has none.
    expect(it.held[answer.id].state).toBe("taken-back");
    expect(box().answers.list.map((each) => box().answers.standing(each).at)).toEqual(said === undefined ? ["unsure"] : []);
    clearOutboxes();
  }
});

test("an answer taken back in the account whose direct copy was used is said to be used", async () => {
  const it = await world();
  const talk = await it.open();
  let took = () => {};
  it.direct = () => new Promise((resolve) => { took = () => resolve(null); });
  void talk.answer("r1", "allow");
  await settle();
  const [{ id }] = box().answers.list;
  it.fake.answerCall("integrated_withdraw", () => { it.states[id] = "given"; throw { message: "that answer was used already", refused: true }; });
  box().answers.change(id);
  await settle(100);
  expect(it.held[id].state).toBe("taken-back");
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toEqual([{ id, label: "Allow once", why: "used" }]);
  // It takes no other answer, and the late reply changes nothing.
  expect(talk.conversation.open[0].answering).toBe(true);
  took();
  await settle(100);
  expect(box().answers.unused).toHaveLength(1);
});

const DAY = 24 * 60 * 60_000;
/** An answer given now, and the phone asleep until `ms` after that. */
async function waited(it: Awaited<ReturnType<typeof world>>, talk: Talk, ms: number, message?: string) {
  const gave = Date.now();
  void talk.answer("r1", message === undefined ? "allow" : "deny", message);
  await settle(6000);
  const [answer] = box().answers.list;
  const wakes = async (ms: number) => { vi.setSystemTime(gave + ms); await settle(20_000); };
  await wakes(ms);
  return { answer, gave, wakes };
}

test("an answer that waited three days in the account is not used, and its words are the user's again", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  const { answer, gave, wakes } = await waited(it, talk, DAY - 60_000, "Not yet");
  expect(box().answers.drops(answer, gave + DAY - 1)).toBeNull();
  await wakes(DAY);
  expect(box().answers.drops(box().answers.list[0], Date.now())).toMatch(/^\w+ at \d/);
  // The account's clock is behind, so it has it waiting still.
  await wakes(3 * DAY);
  expect(it.held[answer.id].state).toBe("taken-back");
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toEqual([{ id: answer.id, label: "Don't allow", why: "expired" }]);
  expect(box().text).toBe("Not yet");
});

test("one that may have reached the account is over only once the account says so, and goes nowhere meanwhile", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  it.fails = "offline";
  const { answer } = await waited(it, talk, 3 * DAY);
  expect(box().answers.list).toHaveLength(1);
  expect(box().answers.unused).toEqual([]);
  it.fails = null;
  await settle(20_000);
  expect(it.held[answer.id].state).toBe("taken-back");
  expect(box().answers.unused).toMatchObject([{ why: "expired" }]);
  await it.back();
  await settle(20_000);
  expect(it.straight()).toEqual([]);
});

test("one the computer took in its last moment is the computer's", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  it.fails = "offline";
  const { answer } = await waited(it, talk, 3 * DAY);
  it.fails = null;
  it.held[answer.id] = { state: "taken", sessionGone: false };
  await settle(20_000);
  expect(box().answers.unused).toEqual([]);
  expect(box().answers.list.map((each) => box().answers.standing(each).at)).toEqual(["computer"]);
});

test("one that went straight is over only once the computer knows nothing of it", async () => {
  for (const [state, why] of [[undefined, ["expired"]], ["given", []], ["unknown", ["unknown"]]] as const) {
    const it = await world();
    const talk = await it.open();
    it.direct = () => { throw { message: "the connection closed", unsure: true }; };
    it.fake.answerCall("integrated_taken", () => { throw { message: AWAY }; });
    void talk.answer("r1", "allow");
    await settle(100);
    const gave = Date.now();
    const [answer] = box().answers.list;
    await it.away();
    it.held[answer.id] = { state: "expired", sessionGone: false };
    vi.setSystemTime(gave + 3 * DAY);
    await settle(20_000);
    expect(box().answers.unused, state).toEqual([]);
    expect(box().answers.standing(box().answers.list[0]).at, state).toBe("unseen");
    expect(box().answers.drops(box().answers.list[0], gave + 2 * DAY), state).toBeNull();
    const before = it.straight().length;
    it.fake.answerCall("integrated_taken", () => ({ states: state ? { [answer.id]: state } : {} }));
    await it.back();
    await talk.retry();
    await settle(20_000);
    expect(box().answers.list, state).toEqual([]);
    expect(box().answers.unused.map((each) => each.why), state).toEqual(why);
    expect(it.straight(), state).toHaveLength(before);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("an app opened after three days ends the answer that waited, and a computer that is there gets none", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  it.fails = "offline";
  void talk.answer("r1", "allow");
  await settle(6000);
  it.fails = null;
  vi.setSystemTime(Date.now() + 3 * DAY);
  it.fake.setSessions(HERE);
  await it.reopen();
  await it.open();
  await settle(20_000);
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toMatchObject([{ why: "expired" }]);
  expect(it.straight()).toEqual([]);
});

test("one so old that the account may have forgotten it was taken can't be told of", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  const { answer, wakes } = await waited(it, talk, 1000);
  delete it.held[answer.id];
  it.fails = "expired";
  await wakes(31 * DAY);
  expect(box().answers.unused).toMatchObject([{ why: "unknown" }]);
});

test("one the account may have forgotten was taken is not known, also as the account says it ended", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  const { answer, wakes } = await waited(it, talk, 1000, "Not yet");
  it.held[answer.id] = { state: "expired", sessionGone: false };
  await wakes(31 * DAY);
  expect(box().answers.unused).toMatchObject([{ why: "unknown" }]);
  expect(box().text).toBe("Not yet");
});

test("one the account may have forgotten was taken is not the user's to change before the computer says", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  const { answer, gave } = await waited(it, talk, 1000);
  it.fails = "expired";
  vi.setSystemTime(gave + 31 * DAY);
  box().answers.change(answer.id);
  await settle(5000);
  expect(box().answers.list.map((each) => box().answers.standing(each).at)).toEqual(["unsure"]);
});

test("an answer that could not be taken back is over only once the computer says so", async () => {
  for (const [state, why] of [[undefined, ["expired"]], ["given", []]] as const) {
    const it = await world();
    const talk = await it.open();
    await it.away();
    it.fails = "offline";
    const { answer, wakes } = await waited(it, talk, DAY);
    it.fails = "unfit";
    await wakes(3 * DAY);
    expect(box().answers.unused, state).toEqual([]);
    expect(box().answers.list.map((each) => box().answers.standing(each).at), state).toEqual(["unseen"]);
    if (state) it.states[answer.id] = state;
    await it.back();
    await talk.retry();
    await settle(20_000);
    expect(box().answers.list, state).toEqual([]);
    expect(box().answers.unused.map((each) => each.why), state).toEqual(why);
    expect(it.straight(), state).toEqual([]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("the words of an answer that is not known are the user's again, and a secret never", async () => {
  const it = await world([ASK]);
  const talk = await it.open();
  it.direct = () => { throw { message: "Chord can't tell whether that answer was used", refused: true }; };
  void talk.answer("r1", "deny", "Not yet");
  await settle(100);
  expect(box().answers.unused).toMatchObject([{ why: "unknown" }]);
  expect(box().text).toBe("Not yet");
  box().text = "";
  box().answers.give({ request: "q1", run: "r", instance: "i", mark: "mark-q" }, { ...SECRET, type: "questionAsked" } as never, { answers: [["hunter2"]] });
  await settle(100);
  expect(box().answers.unused).toMatchObject([{ why: "unknown" }]);
  expect(box().text).toBe("");
});

test("an answer at a computer that let go of what it knew of it is not checked for ever", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  const { answer, gave } = await waited(it, talk, 1000, "Not yet");
  it.held[answer.id] = { state: "taken", sessionGone: false };
  await settle(20_000);
  expect(box().answers.standing(box().answers.list[0]).at).toBe("computer");
  await it.back();
  await talk.retry();
  vi.setSystemTime(gave + 29 * DAY);
  await settle(5000);
  expect(box().answers.list).toHaveLength(1);
  vi.setSystemTime(gave + 61 * DAY);
  await settle(5000);
  expect(box().answers.list).toEqual([]);
  expect(box().answers.unused).toMatchObject([{ why: "unknown" }]);
  expect(box().text).toBe("Not yet");
});

test("an answer the account does not confirm it took back is asked of the computer before the request opens", async () => {
  for (const state of [undefined, "given"] as const) {
    const it = await world();
    const talk = await it.open();
    await it.away();
    it.fails = "offline";
    void talk.answer("r1", "deny", "Not yet");
    await settle(6000);
    it.fails = "unfit";
    const [{ id }] = box().answers.list;
    box().answers.change(id);
    await settle(5000);
    expect(box().answers.list.map((each) => box().answers.standing(each).at), state).toEqual(["unsure"]);
    if (state) {
      it.states[id] = state;
      it.fake.answerCall("integrated_withdraw", () => { throw { message: "that answer was used already", refused: true }; });
    } else it.fake.answerCall("integrated_withdraw", () => null);
    await it.back();
    await talk.retry();
    await settle(60_000);
    expect(box().answers.list, state).toEqual([]);
    expect(box().answers.unused.map((each) => each.why), state).toEqual(state ? ["used"] : []);
    expect(it.straight(), state).toEqual([]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("an answer that never left the phone can be changed at once", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  it.fails = "offline";
  void talk.answer("r1", "allow");
  await settle(6000);
  it.fails = "taken-back";
  box().answers.change(box().answers.list[0].id);
  await settle();
  expect(box().answers.list).toEqual([]);
});

test("a request opens again only once the computer says so where the account refuses an answer it may have", async () => {
  for (const tried of ["unanswered", "by an app that ended", "lost by the account"] as const) for (const state of [undefined, "given"] as const) {
    const of = `${tried}, ${state}`;
    const it = await world();
    let talk = await it.open();
    await it.away();
    if (tried !== "lost by the account") it.fails = "offline";
    void talk.answer("r1", "deny", "Not yet");
    await settle(1000);
    const [{ id }] = box().answers.list;
    it.fails = "unfit";
    if (tried === "by an app that ended") {
      await it.reopen();
      talk = await it.open();
    } else if (tried === "lost by the account") delete it.held[id];
    await settle(60_000);
    expect(box().answers.list.map((each) => [each.id, box().answers.standing(each).at]), of).toEqual([[id, "unsure"]]);
    const asked: unknown[] = [];
    if (state) it.states[id] = state;
    it.fake.answerCall("integrated_withdraw", (params) => {
      asked.push(params);
      if (state) throw { message: "that answer was used already", refused: true };
      return null;
    });
    await it.back();
    await talk.retry();
    await settle(60_000);
    expect(asked, of).toEqual([{ message: id, signed: { from: "phone", written: 7 } }]);
    expect(box().answers.list, of).toEqual([]);
    expect(it.straight(), of).toEqual([]);
    expect(talk.conversation.open[0], of).toMatchObject(state ? { answering: true } : { answering: false, error: "Not sent. Answer again." });
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("a request opens again at once where the account refuses an answer it was never asked to take before", async () => {
  const it = await world();
  const talk = await it.open();
  await it.away();
  it.fails = "unfit";
  void talk.answer("r1", "allow");
  await settle();
  expect(box().answers.list).toEqual([]);
  expect(talk.reconnectingRequest).not.toBeNull();
});

test("an answer that did not go straight after all is asked of the computer where the account may have it", async () => {
  const it = await world();
  const talk = await it.open();
  let lose = () => {};
  it.direct = () => new Promise((_, no) => { lose = () => no({ message: AWAY }); });
  it.fails = "offline";
  void talk.answer("r1", "allow");
  await settle(1000);
  it.fails = "unfit";
  await settle(5000);
  const withdrawn = () => it.fake.calls.filter(({ method }) => method === "integrated_withdraw");
  expect(withdrawn()).toEqual([]);
  await it.away();
  lose();
  await settle(5000);
  expect(box().answers.list.map((each) => box().answers.standing(each).at)).toEqual(["unsure"]);
  it.fake.answerCall("integrated_withdraw", () => null);
  await it.back();
  await talk.retry();
  await settle(60_000);
  expect(withdrawn()).toHaveLength(1);
  expect(box().answers.list).toEqual([]);
  expect(talk.conversation.open[0].answering).toBe(false);
});

test("a start answer left in the account survives a phone restart and loses to the desktop", async () => {
  const it = await world([]);
  const talk = await it.open();
  const start = question("s", "conduct-start");
  talk.syncConduct(session("s", "Planner", { machine: "m", run: "r", instance: "i", conduct: [start] }));
  await it.away();
  void talk.answer(start.request, "allowAlways");
  await settle();
  const [answer] = box().answers.list;
  expect(it.seals()).toMatchObject([{ message: answer.id, answer: {
    request: start.request, run: "r", instance: "i", asked: start.mark, choice: "allowAlways",
  } }]);
  expect(it.straight()).toEqual([]);
  await it.reopen();
  expect(box().answers.list[0].id).toBe(answer.id);
  it.held[answer.id] = { state: "refused", requestOver: true, sessionGone: false };
  await box().answers.look();
  expect(box().answers.list).toHaveLength(0);
  expect(box().answers.unused).toMatchObject([{ label: "Always allow in this project", why: "late" }]);
});
