import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { CANT_TELL, COMPUTER_GONE, EXPIRED, MAY_ARRIVE, NOT_ACCEPTED, NO_IMAGE, Outbox, SESSION_GONE, SESSION_MOVED, UNREADABLE, clearOutboxes, followOutgoing, localTime, outboxOf, savedOutboxes } from "../../src/outbox.svelte";
import { followGate, lock } from "../../src/gate.svelte";
import { Talk } from "../../src/talk.svelte";
import { AWAY, NOT_RUNNING, type MailAsk, type MailOnward, type MailOrphan, type MailStand, type MailState, type SessionsList } from "../../src/phone";
import type { Message } from "$lib/conversation.svelte";
import { fakePhone } from "./fakePhone";

const HERE: SessionsList = { inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] };
const GONE: SessionsList = { ...HERE, machines: [{ ...HERE.machines[0], state: "asleep", follows: "synced" }] };
const [A, B, C] = ["1", "2", "3"].map((digit) => `${digit.repeat(8)}-1111-4111-8111-111111111111`);
const NOW = 1_766_472_480_000;
const stops: (() => void)[] = [];

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(NOW); clearOutboxes(); });
afterEach(() => { for (const stop of stops.splice(0)) stop(); clearOutboxes(); lock.state = "starting"; vi.useRealTimers(); });

/** What the phone keeps beside a sealed file: whether a request with it
    left, whether it was asked back, and what the account last said. */
interface Mark { tried?: boolean; back?: boolean; said?: MailState }

/** What is left of everything where the app ends: the page's words on the
    disk, the sealed files, what the account holds, and what each computer
    was sent directly. */
interface World {
  words: string | null;
  files: string[];
  sealed: [string, MailOrphan][];
  marks: Record<string, Mark>;
  held: Record<string, MailState>;
  direct: { machine: string; id: string; text: string }[];
}

/** What a test sets around the page before it starts. */
interface Around {
  fake: ReturnType<typeof fakePhone>;
  moved: string | null | undefined;
  onward: Record<string, MailOnward>;
  direct: World["direct"];
}

/** A phone with an account that takes messages, unless told otherwise. */
async function account(list = GONE, from?: World, starts: (it: Around) => void = () => {}) {
  const fake = fakePhone();
  fake.setSessions(list);
  await fake.phone.conversationFollow("m", "s");
  /** What the account holds, by id, and its bytes. */
  const held: Record<string, MailState> = { ...from?.held };
  const files = new Set<string>(from?.files);
  /** What was sealed, by id. */
  const sealed = new Map<string, MailOrphan>(from?.sealed);
  const marks: Record<string, Mark> = { ...from?.marks };
  const direct = [...from?.direct ?? []];
  const asks: MailAsk[] = [];
  const it = {
    fake, held, files, marks, asks, direct,
    on: true,
    /** The account and the computer take messages with images. */
    pictures: false,
    /** While set, a deposit is answered once it resolves, and this many
        images are there meanwhile. */
    uploads: null as { done: Promise<void>; sent: number; of: number } | null,
    /** The computer refused what it could not read. */
    unreadable: false,
    /** The answer to every deposit and take-back while set. */
    fails: null as MailState | null,
    /** Deposits get there and their answers are lost. */
    lost: false,
    gone: false,
    /** Where the session of a refused message went, once it did. */
    moved: undefined as string | null | undefined,
    /** Whether messages may be sent on, by computer. */
    onward: {} as Record<string, MailOnward>,
    /** The account does not answer how messages stand. */
    silent: false,
    texts: () => Object.entries(held).filter(([, state]) => state === "waiting").map(([id]) => { const of = sealed.get(id)!; return [of.machine, of.text]; }),
    sent: [] as Record<string, unknown>[],
    of: (kind: MailAsk["ask"]) => asks.filter((ask) => ask.ask === kind),
    deposits: () => asks.flatMap((ask) => ask.ask === "deposit" ? [ask.message] : []),
  };
  const deposit = (id: string): MailState => {
    if (!files.has(id)) return "unfit";
    const mark = marks[id] ??= {};
    if (mark.back) return mark.said ?? "taken-back";
    mark.tried = true;
    if (it.fails) return it.fails;
    held[id] ??= "waiting";
    return it.lost ? "offline" : mark.said = held[id];
  };
  /** What the phone's system does by itself with the app closed. */
  const system = () => { for (const id of sealed.keys()) if (files.has(id) && !marks[id]?.back && !marks[id]?.said) deposit(id); };
  fake.phone.mail = async (ask) => {
    asks.push(ask);
    switch (ask.ask) {
      case "leaves": return it.on && (!ask.images || it.pictures);
      case "seal":
        if (!it.on || (ask.images?.length && !it.pictures)) return null;
        if (!files.has(ask.message)) delete marks[ask.message];
        files.add(ask.message);
        sealed.set(ask.message, { machine: ask.machine, token: ask.token, message: ask.message, text: ask.text, from: "phone", written: Math.floor(ask.written / 1000), was: ask.was ?? null, images: [...ask.images ?? []] });
        if (ask.was) files.delete(ask.was);
        return { from: "phone", written: Math.floor(ask.written / 1000) };
      case "deposit": await it.uploads?.done; return deposit(ask.message);
      case "sent": return it.uploads && { sent: it.uploads.sent, of: it.uploads.of };
      case "said": return Object.fromEntries(ask.messages.flatMap((id) => files.has(id) && marks[id]?.said ? [[id, marks[id].said]] : []));
      case "takeBack": {
        if (!files.has(ask.message)) return "unfit";
        const mark = marks[ask.message] ??= {};
        mark.back = true;
        if (!mark.tried && held[ask.message] === undefined) return mark.said = "taken-back";
        if (it.fails) return it.fails;
        if (held[ask.message] === undefined || held[ask.message] === "waiting") held[ask.message] = "taken-back";
        return mark.said = held[ask.message];
      }
      case "onward": return ask.missing || ask.hops >= 5 ? "collects-none" : it.onward[ask.machine] ?? "gone";
      case "stands":
        if (it.silent) return null;
        return Object.fromEntries(ask.messages.filter((id) => held[id]).map((id): [string, MailStand] => [id, { state: held[id], sessionGone: it.gone, ...(it.unreadable ? { unreadable: true } : {}), ...(held[id] === "refused" && it.moved !== undefined ? { moved: { to: it.moved } } : {}) }]));
      case "forget": ask.messages.forEach((id) => files.delete(id)); return null;
      case "sealed": return ask.messages.filter((id) => files.has(id) || marks[id]);
      case "orphans":
        for (const id of [...files]) if (sealed.get(id)?.was) files.delete(sealed.get(id)!.was!);
        for (const id of ask.gone) if (!ask.messages.includes(id)) files.delete(id);
        return [...files].filter((id) => !ask.messages.includes(id)).flatMap((id) => sealed.get(id) ?? []);
    }
  };
  fake.answerCall("integrated_snapshot", () => ({ run: "r", instance: "i", messages: [] }));
  fake.answerCall("integrated_history", () => ({ cut: false, items: [] }));
  fake.answerCall("integrated_taken", () => ({ states: {} }));
  fake.answerCall("integrated_send", (params) => { it.sent.push(params); });
  let words: string | null = from?.words ?? null;
  fake.phone.outgoing = async (next) => { if (next === undefined) return words; words = next; return null; };
  const follow = async () => {
    stops.push(followOutgoing(fake.phone, () => null));
    await vi.advanceTimersByTimeAsync(0);
  };
  /** All of it as it is now, which nothing later changes. */
  const world = (): World => structuredClone({ words, files: [...files], sealed: [...sealed], marks: structuredClone(marks), held: { ...held }, direct });
  starts(it);
  await follow();
  return Object.assign(it, {
    world, system,
    /** The app is closed and opened again. */
    async reopen() {
      await vi.advanceTimersByTimeAsync(400);
      const kept = words;
      for (const stop of stops.splice(0)) stop();
      clearOutboxes();
      await vi.advanceTimersByTimeAsync(0);
      words = kept;
      asks.length = 0;
      await follow();
    },
    /** The app ends with what `words` said. */
    async crash(at: string | null) {
      for (const stop of stops.splice(0)) stop();
      clearOutboxes();
      await vi.advanceTimersByTimeAsync(0);
      words = at;
      asks.length = 0;
      await follow();
    },
    words: () => words,
  });
}

const send = (it: { fake: ReturnType<typeof fakePhone> }, id: string, text = `Message ${id[0]}`) => void outboxOf("m", "s").send(it.fake.phone, id, text, [], 0);
const settle = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const at = (id: string) => outboxOf("m", "s").standing(id)?.at;

test("the time a message was written is told as the time of day there", () => {
  expect(new Date(localTime(NOW)).getTime()).toBe(NOW);
  expect(localTime(NOW)).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d\d:\d\d$/);
});

test("a message for a computer that is away is in the account at once, and kept there after closing the app", async () => {
  const it = await account();
  send(it, A);
  await settle();
  expect(it.held).toEqual({ [A]: "waiting" });
  expect(it.sent).toEqual([]);
  expect(at(A)).toBe("account");
  await it.reopen();
  await settle();
  expect(at(A)).toBe("account");
  expect(it.deposits()).toEqual([]);
});

test("the message is on the phone's disk before the account is asked to take it", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  let kept: string | null = null;
  it.fake.phone.mail = async (ask) => { if (ask.ask === "deposit") kept = it.words(); return mail(ask); };
  send(it, A);
  await settle();
  expect(JSON.parse(kept!).boxes[0].unsent[0]).toMatchObject({ id: A, mail: { tried: true } });
});

test("it goes straight to the computer too, saying what it is known by", async () => {
  const it = await account(HERE);
  send(it, A);
  await settle();
  expect(it.sent).toEqual([{ message: A, text: "Message 1", images: [], written: NOW, signed: { from: "phone", written: NOW / 1000 } }]);
  expect(at(A)).toBe("computer");
});

test("one sent directly names the message before it that the agent is not known to have", async () => {
  const it = await account();
  send(it, A);
  send(it, B);
  await settle();
  it.held[A] = "taken";
  await outboxOf("m", "s").look();
  it.fake.setSessions(HERE);
  await settle(3000);
  expect(it.sent.map(({ message, after }) => [message, after])).toEqual([[B, A]]);
  // The agent has both, and an image is not left in the account.
  outboxOf("m", "s").settle(A);
  outboxOf("m", "s").settle(B);
  send(it, C);
  await settle();
  expect(it.sent.at(-1)).not.toHaveProperty("after");
  void outboxOf("m", "s").send(it.fake.phone, A, "", [{ mediaType: "image/png", data: "" }], 0);
  await settle();
  expect(it.sent.at(-1)).toMatchObject({ message: A, after: C });
});

test("with the mailbox off none names another", async () => {
  const it = await account(HERE);
  it.on = false;
  send(it, A);
  await settle();
  send(it, B);
  await settle();
  expect(it.sent.map((params) => params.after)).toEqual([undefined, undefined]);
});

test("with the mailbox off it goes as it does without one", async () => {
  const it = await account(HERE);
  it.on = false;
  send(it, A);
  await settle();
  expect(it.deposits()).toEqual([]);
  expect(it.sent).toEqual([{ message: A, text: "Message 1", images: [], written: NOW }]);
  expect(outboxOf("m", "s").standing(A)).toBeNull();
  expect(outboxOf("m", "s").unsent[0].mail).toBeUndefined();
});

test("a deposit whose answer is lost is tried with the same bytes, also by an app started again", async () => {
  const it = await account();
  it.lost = true;
  send(it, A);
  await settle(100);
  expect(it.deposits()).toEqual([A]);
  await it.reopen();
  it.lost = false;
  await settle(3000);
  expect(at(A)).toBe("account");
  expect(it.of("seal")).toEqual([]);
});

test("an app that ends before the message was sealed seals and leaves it when it starts", async () => {
  const it = await account();
  const saved = { version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: A, text: "Message 1", images: [], state: "sending", error: null, alike: 0, doubtful: false, asked: false, at: NOW, mail: { reached: "phone" } }] }] };
  await it.crash(JSON.stringify(saved));
  await settle();
  expect(it.deposits()).toEqual([A]);
  expect(at(A)).toBe("account");
});

test("an app that ends as the account answers asks it again and gets the same", async () => {
  const it = await account();
  it.held[A] = "waiting";
  it.files.add(A);
  const saved = { version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: A, text: "Message 1", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false, at: NOW, mail: { reached: "phone", tried: true, from: "phone", written: 1 } }] }] };
  await it.crash(JSON.stringify(saved));
  await settle();
  expect(at(A)).toBe("account");
  expect(it.files.has(A)).toBe(true);
});

test("several are left in the order written, each naming the one before", async () => {
  const it = await account();
  send(it, A); send(it, B); send(it, C);
  await settle();
  expect(it.deposits()).toEqual([A, B, C]);
  expect(it.of("seal").map((ask) => ask.ask === "seal" && ask.after)).toEqual([null, A, B]);
});

test("one behind an image waits for it, since the computer does not take images from the account", async () => {
  const it = await account();
  await outboxOf("m", "s").asksLeaves(it.fake.phone);
  void outboxOf("m", "s").send(it.fake.phone, A, "Look", [{ mediaType: "image/png", data: "aa" }], 0);
  send(it, B);
  await settle();
  expect(it.deposits()).toEqual([]);
  expect(outboxOf("m", "s").standing(B)).toBeNull();
  it.fake.setSessions(HERE);
  await settle(3000);
  expect(it.sent.map((params) => params.message)).toEqual([A, B]);
});

test("it says that it waits for internet after five seconds, and no more once the account answers", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle(4900);
  expect(at(A)).toBe("sending");
  await settle(200);
  expect(at(A)).toBe("offline");
  await settle(600_000);
  expect(at(A)).toBe("offline");
  expect(it.deposits().length).toBeLessThan(20);
  it.fails = null;
  window.dispatchEvent(new Event("online"));
  await settle();
  expect(at(A)).toBe("account");
});

test("an account that takes no more for now leaves a way to take the message back", async () => {
  const it = await account();
  it.fails = "busy";
  send(it, A);
  await settle(6000);
  expect(outboxOf("m", "s").standing(A)).toEqual({ at: "sending", take: true });
});

test("how far it came never goes back, however the connection comes and goes", async () => {
  const it = await account();
  const box = outboxOf("m", "s");
  send(it, A);
  await settle();
  box.computerAway();
  expect(at(A)).toBe("away");
  it.fake.answerCall("integrated_send", () => { throw { message: AWAY }; });
  it.fake.setSessions(HERE);
  await settle(5000);
  it.fake.setSessions(GONE);
  await settle(5000);
  expect(at(A)).toBe("away");
  it.held[A] = "taken";
  await settle(20_000);
  expect(at(A)).toBe("computer");
  await it.reopen();
  expect(at(A)).toBe("computer");
  box.computerAway();
  expect(at(A)).toBe("computer");
});

test("an account that says it still waits does not take the line back a step", async () => {
  const it = await account();
  send(it, A);
  await settle();
  outboxOf("m", "s").computerAway();
  it.asks.length = 0;
  await settle(60_000);
  expect(it.of("stands").length).toBeGreaterThan(0);
  expect(at(A)).toBe("away");
});

test("a deposit answered after the computer took the message leaves it at the computer", async () => {
  const it = await account(HERE);
  const mail = it.fake.phone.mail!;
  let go = () => {};
  it.fake.phone.mail = async (ask) => {
    if (ask.ask === "deposit") await new Promise<void>((resolve) => { go = resolve; });
    return mail(ask);
  };
  send(it, A);
  await settle();
  expect(at(A)).toBe("computer");
  go();
  await settle();
  expect(it.held[A]).toBe("waiting");
  expect(at(A)).toBe("computer");
});

test("one that may have been left there as the app closed is taken back in the account", async () => {
  const it = await account();
  it.held[A] = "waiting";
  it.files.add(A);
  it.fails = "offline";
  const saved = { version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: A, text: "Message 1", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false, at: NOW, mail: { reached: "phone", from: "phone", written: 1 } }] }] };
  const { restore } = Outbox.prototype;
  // The next deposit has not begun.
  const restored = vi.spyOn(Outbox.prototype, "restore").mockImplementation(function (this: Outbox, ...given) {
    restore.apply(this, given);
    this.takeBackMailed(it.fake.phone, A);
  });
  await it.crash(JSON.stringify(saved));
  restored.mockRestore();
  it.fails = null;
  await settle(60_000);
  expect(it.held[A]).toBe("taken-back");
  expect(outboxOf("m", "s").text).toBe("Message 1");
});

test("a message the computer collected first is not doubted when it also comes directly", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.fake.answerCall("integrated_send", () => { throw { message: "that message was sent already", refused: true }; });
  it.fake.setSessions(HERE);
  await settle(3000);
  expect(at(A)).toBe("computer");
});

test("a lost answer of the computer is asked again under the same id, whatever its history says", async () => {
  const it = await account(HERE);
  let lost = true;
  it.fake.answerCall("integrated_history", () => { throw { message: "unreadable" }; });
  it.fake.answerCall("integrated_send", (params) => { it.sent.push(params); if (lost) { lost = false; throw { message: "lost", unsure: true }; } });
  send(it, A);
  await settle(3000);
  expect(it.sent.map((params) => params.message)).toEqual([A, A]);
  expect(at(A)).toBe("computer");
});

test("a computer whose run is just ending is asked again, and one that started it itself is no failure", async () => {
  const it = await account(HERE);
  const answers = [() => { throw { message: "the session does not run", refused: true }; }, () => { throw { message: "The session is not running." }; }, () => {}];
  it.fake.answerCall("integrated_send", () => answers.shift()!());
  it.fake.answerCall("sessions_held_resume", () => { throw { message: "the session s runs already", refused: true }; });
  send(it, A);
  await settle(5000);
  expect(at(A)).toBe("computer");
});

test("one the account has comes back into the composer once the account says so", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.fails = "offline";
  const box = outboxOf("m", "s");
  expect(box.takeBackMailed(it.fake.phone, A)).toBe(true);
  await settle(60_000);
  expect(at(A)).toBe("back");
  expect(box.text).toBe("");
  it.fails = null;
  await settle(60_000);
  expect(box.unsent).toEqual([]);
  expect(box.text).toBe("Message 1");
  expect(it.held[A]).toBe("taken-back");
  expect(it.files.size).toBe(0);
});

test("a take-back goes on after the app was closed, and the message goes nowhere meanwhile", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.fails = "offline";
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await it.reopen();
  expect(at(A)).toBe("back");
  it.fake.setSessions(HERE);
  await settle(5000);
  expect(it.sent).toEqual([]);
  it.fails = null;
  await settle(60_000);
  expect(outboxOf("m", "s").text).toBe("Message 1");
  expect(it.deposits()).toEqual([]);
});

test("a take-back while a deposit is under way ends it in the account whichever comes first", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  let go = () => {};
  it.fake.phone.mail = async (ask) => {
    if (ask.ask === "deposit") { it.marks[ask.message] = { tried: true }; await new Promise<void>((resolve) => { go = resolve; }); }
    return mail(ask);
  };
  send(it, A);
  await settle();
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await settle();
  go();
  await settle();
  expect(it.held[A]).toBe("taken-back");
  expect(outboxOf("m", "s").text).toBe("Message 1");
  expect(outboxOf("m", "s").unsent).toEqual([]);
});

test("one the computer has is asked back from the computer", async () => {
  const it = await account(HERE);
  send(it, A);
  await settle();
  it.held[A] = "taken";
  let reached = false;
  it.fake.answerCall("integrated_withdraw", () => { if (!reached) throw { message: AWAY }; });
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await settle(5000);
  expect(at(A)).toBe("back");
  reached = true;
  await settle(60_000);
  expect(outboxOf("m", "s").text).toBe("Message 1");
});

test("one the agent read in the same moment stays, and says so", async () => {
  const it = await account(HERE);
  send(it, A);
  await settle();
  it.held[A] = "taken";
  it.fake.answerCall("integrated_withdraw", () => { throw { message: "the agent took that message", refused: true }; });
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "given" } }));
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await settle();
  expect(outboxOf("m", "s").standing(A)).toEqual({ at: "late", take: false });
  expect(outboxOf("m", "s").text).toBe("");
  expect(outboxOf("m", "s").unsent).toEqual([]);
});

test("a message taken back before it went anywhere is only the phone's", async () => {
  const it = await account();
  it.on = true;
  const mail = it.fake.phone.mail!;
  let go = () => {};
  it.fake.phone.mail = async (ask) => { if (ask.ask === "seal") await new Promise<void>((resolve) => { go = resolve; }); return mail(ask); };
  send(it, A);
  await settle();
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  go();
  await settle(1000);
  expect(outboxOf("m", "s").text).toBe("Message 1");
  expect(it.of("deposit")).toEqual([]);
  expect(it.held).toEqual({});
  expect(it.files.size).toBe(0);
});

test.each([["expired", false, EXPIRED], ["refused", true, SESSION_GONE], ["refused", false, NOT_ACCEPTED]] as const)(
  "one the account says is %s is not sent, and its words stay", async (state, gone, error) => {
    const it = await account();
    send(it, A);
    await settle();
    it.held[A] = state;
    it.gone = gone;
    await settle(20_000);
    expect(outboxOf("m", "s").unsent).toMatchObject([{ id: A, text: "Message 1", state: "dropped", error, spent: true }]);
  });

test("one whose computer was removed is said to be not sent only where the account never had it", async () => {
  const it = await account();
  it.fails = "computer-gone";
  send(it, A);
  await settle();
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: COMPUTER_GONE }]);
  expect(box().unsent[0].machineGone).toBeUndefined();
  it.fails = null;
  send(it, B);
  await settle();
  // The account has nothing of it, and does not know the computer.
  delete it.held[B];
  it.fails = "computer-gone-unsure";
  await settle(20_000);
  const left = { id: B, text: "Message 2", state: "dropped", error: CANT_TELL, machineGone: true, spent: true };
  expect(box().unsent[1]).toMatchObject(left);
  expect(box().standing(B)).toBeNull();
  await it.reopen();
  expect(box().unsent[1]).toMatchObject(left);
});

test("one that waited too long or whose removal is undone is no more said to be not sent where its computer may have had it", async () => {
  for (const how of ["old", "undone"]) {
    const it = await account();
    send(it, A);
    await settle();
    it.fails = "computer-gone-unsure";
    if (how === "old") {
      delete it.held[A];
      await wakes(3 * DAY);
    } else await undone(it);
    await settle(20_000);
    expect(box().unsent, how).toMatchObject([{ id: A, text: "Message 1", state: "dropped", error: CANT_TELL, machineGone: true }]);
    expect(it.of("seal"), how).toHaveLength(1);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    vi.setSystemTime(NOW);
  }
});

test("a message the computer refuses is taken back in the account before anything else can take it", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.fails = "offline";
  it.fake.answerCall("integrated_send", () => { throw { message: "too large", refused: true }; });
  it.fake.setSessions(HERE);
  await settle(3000);
  expect(outboxOf("m", "s").unsent).toMatchObject([{ state: "failed" }]);
  await it.reopen();
  it.fails = null;
  await settle(60_000);
  expect(it.held[A]).toBe("taken-back");
  expect(JSON.parse(savedOutboxes()).boxes[0].cancels).toBeUndefined();
});

test("a message that ended is sent again as another one", async () => {
  const it = await account();
  const talk = new Talk(it.fake.phone, "m", "s");
  void talk.send("Open a PR", [], A);
  await settle();
  it.held[A] = "expired";
  await settle(20_000);
  talk.retryMessage(A);
  await settle();
  const box = outboxOf("m", "s");
  expect(box.unsent).toHaveLength(1);
  expect(box.unsent[0].id).not.toBe(A);
  expect(at(box.unsent[0].id)).toBe("account");
  talk.close();
});

test("one the account no longer knows is left there again", async () => {
  const it = await account();
  send(it, A);
  await settle();
  delete it.held[A];
  await settle(20_000);
  expect(it.held[A]).toBe("waiting");
  expect(at(A)).toBe("account");
});

test("sealed bytes of a message that is done with are deleted when the app starts, and it is not sent again", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  it.fake.phone.mail = async (ask) => { if (ask.ask === "forget") throw { message: "disk" }; return mail(ask); };
  send(it, A);
  send(it, B);
  await settle();
  outboxOf("m", "s").takeBackMailed(it.fake.phone, B);
  await settle();
  expect([...it.files]).toEqual([A, B]);
  await it.reopen();
  expect([...it.files]).toEqual([A]);
  expect(outboxOf("m", "s").unsent.map(({ id }) => id)).toEqual([A]);
  expect(outboxOf("m", "s").text).toBe("Message 2");
});

test("a message whose words could not be saved is found by its sealed bytes and goes on under its id", async () => {
  const it = await account();
  send(it, A);
  await settle(400);
  it.fails = "offline";
  const kept = it.words()!;
  const write = it.fake.phone.outgoing!;
  it.fake.phone.outgoing = async (words) => { if (words !== undefined) throw Error("disk"); return write(); };
  await settle(1000);
  send(it, B);
  outboxOf("m", "other").send(it.fake.phone, C, "Elsewhere", [], 0);
  await settle(400);
  it.fake.phone.outgoing = write;
  await it.crash(kept);
  expect([...it.files]).toEqual([A, B, C]);
  expect(outboxOf("m", "s").unsent.map(({ id, text }) => [id, text])).toEqual([[A, "Message 1"], [B, "Message 2"]]);
  expect(outboxOf("m", "other").unsent.map(({ text }) => text)).toEqual(["Elsewhere"]);
  it.fails = null;
  outboxOf("m", "s").nudge();
  outboxOf("m", "other").nudge();
  await settle();
  expect(it.held).toEqual({ [A]: "waiting", [B]: "waiting", [C]: "waiting" });
});

test("no saved words at all still leave what was sealed", async () => {
  const it = await account();
  send(it, A);
  await settle();
  await it.crash(null);
  expect(outboxOf("m", "s").unsent.map(({ id }) => id)).toEqual([A]);
});

test("a message the computer has not claimed yet is asked about in the account until it is refused there", async () => {
  const it = await account();
  send(it, A);
  await settle();
  const waits: Record<string, string> = { [A]: "claim" };
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "held" }, waits }));
  const box = outboxOf("m", "s");
  const reads = async () => box.reconcile(box.held, { waiting: [], history: null, taken: await box.kept(it.fake.phone, box.uncertain) });
  await reads();
  expect(at(A)).toBe("account");
  it.gone = true;
  it.held[A] = "refused";
  await box.look();
  expect(box.unsent[0]).toMatchObject({ state: "dropped", error: SESSION_GONE });
});

test("a message the account says was taken stays with the computer while its claim is made again", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.held[A] = "taken";
  const box = outboxOf("m", "s");
  await box.look();
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "held" }, waits: { [A]: "claim" } }));
  box.reconcile(box.held, { waiting: [], history: { cut: false, items: [] }, taken: await box.kept(it.fake.phone, box.uncertain) });
  expect(box.unsent[0].state).toBe("held");
  expect(at(A)).toBe("computer");
});

test("a message sent as the phone locks is left in the account while it is locked", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  let locked = false;
  it.fake.phone.mail = async (ask) => { if (locked && (ask.ask === "seal" || ask.ask === "stands")) throw { message: "Chord is locked." }; return mail(ask); };
  const outgoing = it.fake.phone.outgoing!;
  it.fake.phone.outgoing = async (words) => { if (words !== undefined) locked = true; return outgoing(words); };
  send(it, A);
  await settle();
  expect(it.held).toEqual({ [A]: "waiting" });
});

test("a run that ends leaves the line of a message in the account as it is", async () => {
  const it = await account();
  const talk = new Talk(it.fake.phone, "m", "s");
  await talk.open();
  await settle();
  void talk.send("Open a PR", [], A);
  await settle();
  it.fake.tellItem({ event: { type: "exited", code: 0, clean: true, id: "r" } as never });
  expect(talk.conversation.messages[A]).toMatchObject({ placed: false });
  expect(at(A)).toBe("account");
  talk.close();
});

test("an outbox that is cleared leaves nothing more", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle(100);
  const before = it.deposits().length;
  clearOutboxes();
  await settle(120_000);
  expect(it.deposits().length).toBe(before);
  expect(new Outbox("m", "s").standing(A)).toBeNull();
});

test("one the account gives out no more comes back only once the computer says so too, where it went there", async () => {
  const it = await account(HERE);
  send(it, A);
  await settle();
  expect([at(A), it.held[A]]).toEqual(["computer", "waiting"]);
  const asked: unknown[] = [];
  let reached = false;
  it.fake.answerCall("integrated_withdraw", (params) => { if (!reached) throw { message: AWAY }; asked.push(params); });
  const box = outboxOf("m", "s");
  box.takeBackMailed(it.fake.phone, A);
  await settle(5000);
  expect(it.held[A]).toBe("taken-back");
  expect(box.standing(A)).toEqual({ at: "unsure", take: false });
  expect(box.text).toBe("");
  await it.reopen();
  await settle(5000);
  expect(at(A)).toBe("unsure");
  reached = true;
  await settle(60_000);
  expect(asked).toEqual([{ message: A, signed: { from: "phone", written: NOW / 1000 } }]);
  expect(outboxOf("m", "s").text).toBe("Message 1");
  expect(outboxOf("m", "s").unsent).toEqual([]);
});

test("one whose answer from the computer was lost is not said to be taken back", async () => {
  const it = await account(HERE);
  it.fake.answerCall("integrated_send", () => { throw { message: "lost", unsure: true }; });
  it.fake.answerCall("integrated_withdraw", () => { throw { message: "no such message", refused: true }; });
  send(it, A);
  await settle(100);
  const box = outboxOf("m", "s");
  box.takeBackMailed(it.fake.phone, A);
  await settle(10_000);
  expect(at(A)).toBe("unsure");
  // The computer gave it to the agent after its short wait for the account.
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "given" } }));
  await settle(60_000);
  expect(box.standing(A)).toEqual({ at: "late", take: false });
  expect(box.text).toBe("");
});

test("one whose computer left the account before it answered can't be told", async () => {
  const it = await account(HERE);
  send(it, A);
  await settle();
  it.held[A] = "computer-gone";
  const box = outboxOf("m", "s");
  box.takeBackMailed(it.fake.phone, A);
  await settle();
  expect(box.unsent).toMatchObject([{ id: A, state: "dropped", error: CANT_TELL, machineGone: true }]);
  expect(box.text).toBe("");
});

test("one taken back by an app that ended before it kept that is asked of the computer", async () => {
  const it = await account(HERE);
  it.held[A] = "taken-back";
  it.files.add(A);
  it.fake.answerCall("integrated_withdraw", () => { throw { message: AWAY }; });
  it.fake.setSessions(GONE);
  const saved = { version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: A, text: "Message 1", images: [], state: "waiting", error: null, alike: 0, doubtful: true, asked: false, at: NOW, mail: { reached: "account", tried: true, direct: true, from: "phone", written: 1 } }] }] };
  await it.crash(JSON.stringify(saved));
  await settle(20_000);
  expect(at(A)).toBe("unsure");
});

test("a message goes to the computer only once the phone kept that it does", async () => {
  const it = await account();
  send(it, A);
  await settle(500);
  const before = it.words();
  const write = it.fake.phone.outgoing!;
  it.fake.phone.outgoing = async () => { throw Error("disk"); };
  it.fake.setSessions(HERE);
  await settle(10_000);
  expect(it.sent).toEqual([]);
  expect([at(A), it.held[A]]).toEqual(["account", "waiting"]);
  // Nothing went there, so the words come back with no word from it.
  it.fake.phone.outgoing = write;
  it.fake.setSessions(GONE);
  await it.crash(before);
  await settle();
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await settle();
  expect(outboxOf("m", "s").text).toBe("Message 1");
});

test("a message whose way could not be kept goes once it can, and is then the computer's to give back", async () => {
  const it = await account();
  send(it, A);
  await settle(500);
  const write = it.fake.phone.outgoing!;
  it.fake.phone.outgoing = async () => { throw Error("disk"); };
  it.fake.setSessions(HERE);
  await settle(10_000);
  let kept: string | null = null;
  it.fake.answerCall("integrated_send", (params) => { kept ??= it.words(); it.sent.push(params); });
  it.fake.phone.outgoing = write;
  await settle(4000);
  expect(it.sent.map(({ message }) => message)).toEqual([A]);
  it.fake.setSessions(GONE);
  it.fake.answerCall("integrated_withdraw", () => { throw { message: AWAY }; });
  await it.crash(kept);
  await settle();
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await settle(5000);
  expect(at(A)).toBe("unsure");
  expect(outboxOf("m", "s").text).toBe("");
});

test("a message for a session that is started again goes there only once the phone kept that it does", async () => {
  const it = await account(HERE);
  const write = it.fake.phone.outgoing!;
  let runs = false;
  it.fake.answerCall("sessions_held_resume", () => { runs = true; it.fake.phone.outgoing = async () => { throw Error("disk"); }; return { machine: "m", token: "s" }; });
  it.fake.answerCall("integrated_send", (params) => { if (!runs) throw { message: NOT_RUNNING }; it.sent.push(params); });
  send(it, A);
  await settle(10_000);
  expect(runs).toBe(true);
  expect(it.sent).toEqual([]);
  it.fake.phone.outgoing = write;
  await settle(4000);
  expect(it.sent.map(({ message }) => message)).toEqual([A]);
});

test("the words of a later message that went by the account are not taken for an earlier one that may still arrive", async () => {
  const it = await account();
  const b = outboxOf("m", "s");
  const earlier = { id: A, text: "Go on", images: [], state: "dropped", error: MAY_ARRIVE, alike: 0, doubtful: true, asked: false, at: NOW - 60_000 };
  b.restore(it.fake.phone, { machine: "m", token: "s", text: "", images: [], missingImages: false, unsent: [earlier], doubts: [] } as never);
  send(it, B, "Go on");
  await settle();
  expect(it.held).toEqual({ [B]: "waiting" });
  expect(b.unsent[1]).toMatchObject({ state: "waiting", doubtful: false });
  // The computer collected it, and its harness numbers the messages itself.
  const history = (count: number) => ({ cut: false, items: Array.from({ length: count }, (_, at) => ({ at, event: { type: "message", message: `item-${at}`, text: "Go on", images: [], state: "sent", error: null } })) });
  b.reconcile([], { history: history(1) as never, waiting: [], taken: null });
  expect(b.unsent.map(({ id, error }) => ({ id, error }))).toEqual([{ id: A, error: MAY_ARRIVE }, { id: B, error: null }]);
  b.reconcile([], { history: history(2) as never, waiting: [], taken: null });
  expect(b.unsent.map(({ id }) => id)).not.toContain(A);
});

/** The session went to the computer "n", and the one it was at refuses what
    it had not collected. */
function movesOn(it: Awaited<ReturnType<typeof account>>, to: string | null = "n") {
  it.moved = to;
  it.onward.n ??= "collects";
  for (const id of Object.keys(it.held)) if (it.held[id] === "waiting") it.held[id] = "refused";
}
const old = () => outboxOf("m", "s");
const there = () => outboxOf("n", "s");
/** Both computers are connected, and "n" does not list the session yet. */
const UNLISTED: SessionsList = { ...HERE, machines: [...HERE.machines, { ...HERE.machines[0], device: "n", name: "Juniper" }] };
const BOTH: SessionsList = { ...UNLISTED, sessions: [{ machine: "n", token: "s", held: true } as SessionsList["sessions"][number]] };

test("a message refused since its session moved goes to the new computer once, as another message", async () => {
  const it = await account();
  send(it, A);
  await settle();
  movesOn(it);
  await old().look();
  await settle();
  expect(old().unsent).toEqual([]);
  const [message] = there().unsent;
  expect(message).toMatchObject({ was: A, text: "Message 1", at: NOW, alike: -1, hops: 1 });
  expect(message.id).not.toBe(A);
  expect(it.held).toEqual({ [A]: "refused", [message.id]: "waiting" });
  expect(it.of("seal").at(-1)).toMatchObject({ machine: "n", token: "s", was: A, after: null });
  expect(there().standing(message.id)?.at).toBe("account");
  await settle(120_000);
  await it.reopen();
  await settle(120_000);
  expect(it.texts()).toEqual([["n", "Message 1"]]);
  expect([...it.files]).toEqual([message.id]);
});

test("several go on in the order written, each naming the one before", async () => {
  const it = await account();
  for (const id of [A, B, C]) send(it, id);
  await settle();
  movesOn(it);
  await old().look();
  await settle(10_000);
  expect(it.texts()).toEqual([["n", "Message 1"], ["n", "Message 2"], ["n", "Message 3"]]);
  const [a, b] = there().unsent.map(({ id }) => id);
  expect(it.of("seal").slice(3)).toMatchObject([{ after: null, was: A }, { after: a, was: B }, { after: b, was: C }]);
});

test("one refused before the one written ahead of it waits for that one", async () => {
  const it = await account();
  for (const id of [A, B]) send(it, id);
  await settle();
  it.moved = "n";
  it.onward.n = "collects";
  it.held[B] = "refused";
  await old().look();
  await settle(6000);
  expect(old().standing(B)).toEqual({ at: "onward", machine: "n", take: true });
  expect(there().unsent).toEqual([]);
  it.held[A] = "refused";
  await settle(6000);
  expect(it.texts()).toEqual([["n", "Message 1"], ["n", "Message 2"]]);
});

test("equal messages each go on once", async () => {
  const it = await account();
  for (const id of [A, B]) send(it, id, "Go on");
  await settle();
  movesOn(it);
  await old().look();
  await settle(10_000);
  expect(it.texts()).toEqual([["n", "Go on"], ["n", "Go on"]]);
});

/** The session is at "n" now: "m" gives nothing more to an agent, and "n"
    has what it was sent directly. */
function computers(it: Around) {
  it.moved = "n";
  it.onward.n = "collects";
  it.fake.answerCall("integrated_send", (params, of) => {
    if (of.machine === "m") throw { message: "the session let go of that message before the agent took it" };
    if (!it.direct.some(({ id }) => id === params.message)) it.direct.push({ machine: of.machine, id: params.message as string, text: params.text as string });
  });
  it.fake.answerCall("integrated_taken", (params, of) => ({
    states: Object.fromEntries((params.messages as string[]).flatMap((id) =>
      of.machine === "m" ? [[id, "refused"]] : it.direct.some((one) => one.id === id) ? [[id, "given"]] : [])),
  }));
}

/** What the agent at `machine` gets, in order: what came directly, and what
    its computer then collects, each id once. */
function gets(it: Awaited<ReturnType<typeof account>>, machine: string) {
  const { sealed, held, direct } = it.world();
  const texts = new Map(direct.filter((one) => one.machine === machine).map(({ id, text }) => [id, text]));
  const files = new Map(sealed);
  for (const [id, state] of Object.entries(held)) {
    if (state === "waiting" && files.get(id)!.machine === machine && !texts.has(id)) texts.set(id, files.get(id)!.text);
  }
  return [...texts].map(([id, text]) => ({ id, text }));
}

for (const [how, list] of [["away", GONE], ["connected", BOTH], ["connected and not listing the session yet", UNLISTED]] as const) {
  test(`an app that ends at any step of sending on sends the words once, in order, with the new computer ${how}`, async () => {
    const it = await account();
    for (const id of [A, B]) send(it, id);
    await settle(400);
    computers(it);
    for (const id of [A, B]) it.held[id] = "refused";

    // Everything as it is before and after each thing the page does.
    const steps: { at: string; world: World }[] = [];
    const step = (at: string) => { steps.push({ at, world: it.world() }); };
    const mail = it.fake.phone.mail!;
    it.fake.phone.mail = async (ask) => {
      step(`before ${ask.ask}`);
      const older = ask.ask === "seal" && ask.was && it.files.has(ask.was) ? ask.was : null;
      // The phone could not delete the second one's old file.
      const answer = await mail(ask.ask === "forget" ? { ...ask, messages: ask.messages.filter((id) => id !== B) } : ask);
      if (older) {
        // The new file is written before the old one is deleted.
        const world = it.world();
        steps.push({ at: "between the files", world: { ...world, files: [...world.files, older] } });
      }
      step(`after ${ask.ask}`);
      return answer;
    };
    const write = it.fake.phone.outgoing!;
    it.fake.phone.outgoing = async (words) => { step("before a save"); const answer = await write(words); step("after a save"); return answer; };
    const call = it.fake.phone.conversationCall;
    it.fake.phone.conversationCall = (async (...args: Parameters<typeof call>) => {
      step(`before ${args[2]}`);
      const answer = await call(...args);
      step(`after ${args[2]}`);
      return answer;
    }) as typeof call;
    it.fake.setSessions(list);
    await old().look();
    await settle(10_000);
    const words = ["Message 1", "Message 2"];
    expect(gets(it, "n").map(({ text }) => text)).toEqual(words);
    const kinds = new Set(steps.map(({ at }) => at));
    for (const at of ["after stands", "after onward", "after a save", "between the files", "after deposit", ...(how === "connected" ? ["after integrated_send"] : [])]) expect(kinds).toContain(at);

    for (const stop of stops.splice(0)) stop();
    for (const [n, { at, world }] of steps.entries()) {
      clearOutboxes();
      await settle();
      const again = await account(list, structuredClone(world), computers);
      await settle(120_000);
      const name = `${n}: ${at}`;
      const got = gets(again, "n");
      expect(got.map(({ text }) => text), name).toEqual(words);
      expect(gets(again, "m"), name).toEqual([]);
      // None goes under the id it was refused by, and one the account, a
      // file or a computer had already keeps the id it had there.
      for (const { id } of got) expect([A, B], name).not.toContain(id);
      const had = [...Object.keys(world.held), ...world.files, ...world.direct.map(({ id }) => id)].filter((id) => id !== A && id !== B);
      for (const id of had) expect(got.map((one) => one.id), name).toContain(id);
      // Once the page kept an id for the words, they go under no other.
      const saved = JSON.parse(world.words!).boxes.flatMap((box: { unsent: { id: string; onward?: { id: string } }[] }) => box.unsent.map((one) => one.onward?.id ?? one.id));
      for (const id of saved.filter((id: string) => id !== A && id !== B)) expect(got.map((one) => one.id), name).toContain(id);
      for (const stop of stops.splice(0)) stop();
    }
  });
}

test("saved words from before the refusal do not send again what is sealed for the new computer", async () => {
  const it = await account();
  send(it, A);
  await settle(400);
  const before = it.words();
  movesOn(it);
  await old().look();
  await settle(400);
  const [{ id }] = there().unsent;
  await it.crash(before);
  await settle(10_000);
  expect(old().unsent).toEqual([]);
  expect(there().unsent).toMatchObject([{ id, was: A }]);
  expect(it.texts()).toEqual([["n", "Message 1"]]);
});

test("nothing is sealed or sent for the new computer until the phone kept that it goes there", async () => {
  const it = await account();
  send(it, A);
  await settle(400);
  const write = it.fake.phone.outgoing!;
  it.fake.phone.outgoing = async () => { throw Error("disk"); };
  it.fake.setSessions(BOTH);
  movesOn(it);
  await old().look();
  await settle(10_000);
  expect(there().unsent).toHaveLength(1);
  expect([it.of("seal").length, it.sent.length]).toEqual([1, 0]);
  expect([...it.files]).toEqual([A]);
  it.fake.phone.outgoing = write;
  await settle(4000);
  expect(it.texts()).toEqual([["n", "Message 1"]]);
  expect([...it.files]).toEqual([there().unsent[0].id]);
});

test("a lost answer to leaving it at the new computer is asked for again under the same id", async () => {
  const it = await account();
  send(it, A);
  await settle();
  movesOn(it);
  it.lost = true;
  await old().look();
  await settle(10_000);
  const [{ id }] = there().unsent;
  await it.reopen();
  await settle(5000);
  it.lost = false;
  await settle(60_000);
  expect(new Set(it.deposits())).toEqual(new Set([id]));
  expect(there().standing(id)?.at).toBe("account");
  expect(it.texts()).toEqual([["n", "Message 1"]]);
});

test("a deposit answered as refused asks the account why", async () => {
  const it = await account();
  it.held[A] = "refused";
  movesOn(it);
  send(it, A);
  await settle(100);
  expect(it.texts()).toEqual([["n", "Message 1"]]);
});

test("an account that can't tell yet of the new computer is asked again", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.onward.n = "later";
  movesOn(it);
  await old().look();
  await settle(5000);
  expect(old().standing(A)).toEqual({ at: "onward", machine: "n", take: true });
  await it.reopen();
  it.onward.n = "collects";
  await settle(5000);
  expect(it.texts()).toEqual([["n", "Message 1"]]);
});

test("a phone that locks in between sends it on once it opens", async () => {
  const it = await account();
  send(it, A);
  await settle();
  const mail = it.fake.phone.mail!;
  let locked = false;
  it.fake.phone.mail = async (ask) => {
    if (ask.ask === "onward") locked = true;
    if (locked && ["onward", "seal", "stands"].includes(ask.ask)) throw { message: "Chord is locked." };
    return mail(ask);
  };
  movesOn(it);
  await old().look();
  await settle(5000);
  expect(it.texts()).toEqual([]);
  expect(old().standing(A)?.at).toBe("onward");
  locked = false;
  it.fake.phone.mail = mail;
  stops.push(followGate(it.fake.phone));
  it.fake.tell({ state: "open", ask: false });
  await settle(120_000);
  expect(it.texts()).toEqual([["n", "Message 1"]]);
});

test("a session that moves again before the message got there takes it along once more", async () => {
  const it = await account();
  send(it, A);
  await settle();
  movesOn(it);
  await old().look();
  await settle();
  const [{ id }] = there().unsent;
  it.onward.o = "collects";
  movesOn(it, "o");
  await there().look();
  await settle();
  expect(there().unsent).toEqual([]);
  expect(outboxOf("o", "s").unsent).toMatchObject([{ was: id, hops: 2 }]);
  expect(it.texts()).toEqual([["o", "Message 1"]]);
});

test.each([[{ hops: 5 }, false, 5], [{ missingImages: true }, true, 0]])("the phone decides whether a message with %o goes on", async (more, missing, hops) => {
  const it = await account();
  it.held[A] = "waiting";
  it.files.add(A);
  const unsent = { id: A, text: "Message 1", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false, at: NOW, mail: { reached: "account", tried: true, from: "phone", written: 1 }, ...more };
  await it.crash(JSON.stringify({ version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [unsent] }] }));
  await settle();
  movesOn(it);
  await old().look();
  await settle();
  expect(it.of("onward")).toEqual([{ ask: "onward", machine: "n", images: missing, missing, hops }]);
  expect(old().unsent).toMatchObject([{ id: A, state: "dropped", error: SESSION_MOVED }]);
  expect(it.texts()).toEqual([]);
});

test("computers that each name the other do not pass a message round for ever", async () => {
  const it = await account();
  it.onward.m = "collects";
  send(it, A);
  await settle();
  for (let turn = 0; turn < 10; turn += 1) {
    const [box, to] = old().unsent.length ? [old(), "n"] : [there(), "m"];
    movesOn(it, to);
    await box.look();
    await settle();
  }
  expect([...old().unsent, ...there().unsent]).toMatchObject([{ state: "dropped", error: SESSION_MOVED }]);
  // That computer is still one of the account.
  expect([...old().unsent, ...there().unsent][0].movedOut).toBe(undefined);
  expect(it.of("seal")).toHaveLength(6);
});

test("one taken back before it goes on returns to the composer and goes nowhere", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.onward.n = "later";
  movesOn(it);
  await old().look();
  await settle();
  expect(old().takeBackMailed(it.fake.phone, A)).toBe(true);
  expect(old().text).toBe("Message 1");
  it.onward.n = "collects";
  await settle(60_000);
  expect(it.texts()).toEqual([]);
  expect([...old().unsent, ...there().unsent]).toEqual([]);
});

test("one being taken back as it is refused is not sent on", async () => {
  const it = await account();
  send(it, A);
  await settle();
  movesOn(it);
  const looked = old().look();
  old().takeBackMailed(it.fake.phone, A);
  await looked;
  await settle(30_000);
  expect(old().text).toBe("Message 1");
  expect(it.texts()).toEqual([]);
  expect([...old().unsent, ...there().unsent]).toEqual([]);
});

test("one that was removed and may still arrive is gone once it is refused, and not sent on", async () => {
  const it = await account(HERE);
  it.fake.answerCall("integrated_send", () => { throw { message: "lost", unsure: true }; });
  it.fake.answerCall("integrated_withdraw", () => { throw { message: "lost", unsure: true }; });
  send(it, A);
  await settle(100);
  await old().requestRemoval(it.fake.phone, A);
  expect(old().unsent).toMatchObject([{ id: A, error: MAY_ARRIVE }]);
  movesOn(it);
  await old().look();
  await settle(10_000);
  expect([...old().unsent, ...there().unsent]).toEqual([]);
  expect(it.texts()).toEqual([]);
});

test("a computer that says it refused the message is believed only as far as the account says why", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "refused" } }));
  movesOn(it);
  it.silent = true;
  await expect(old().kept(it.fake.phone, [A])).rejects.toMatchObject({ unsure: true });
  expect(old().unsent[0].state).toBe("waiting");
  it.silent = false;
  expect(await old().kept(it.fake.phone, [A])).toEqual({});
  await settle();
  expect(it.texts()).toEqual([["n", "Message 1"]]);
});

test("a computer that let go of a message it refused has it sent on, not marked", async () => {
  const it = await account(BOTH);
  const letGo = "the session let go of that message before the agent took it";
  it.fake.answerCall("integrated_send", (params, of) => {
    if (of.machine === "m") { movesOn(it); it.silent = false; throw { message: letGo }; }
    it.sent.push(params);
  });
  const marked: string[] = [];
  old().shown = { failed: (id) => marked.push(id), uncertain: (id) => marked.push(id), starting() {}, started() {}, readAgain() {} };
  send(it, A);
  await settle(5000);
  expect(marked).toEqual([]);
  expect(it.sent).toHaveLength(1);
  expect(there().unsent).toMatchObject([{ was: A, id: it.sent[0].message }]);
});

for (const [why, to, may, movedTo] of [
  ["is not known", null, "collects", undefined],
  ["left the account", "n", "gone", "n"],
  ["collects no messages", "n", "collects-none", "n"],
] as const) {
  test(`where the new computer ${why} the message says that the session moved, and goes only when asked`, async () => {
    const it = await account();
    send(it, A);
    await settle();
    it.onward.n = may;
    movesOn(it, to);
    await old().look();
    await settle(60_000);
    expect(old().unsent).toMatchObject([{ id: A, state: "dropped", error: SESSION_MOVED, text: "Message 1", ...(movedTo ? { movedTo } : {}) }]);
    expect(it.texts()).toEqual([]);
    await it.reopen();
    await settle(60_000);
    expect(old().unsent).toMatchObject([{ id: A, state: "dropped", error: SESSION_MOVED }]);
    old().sendThere(it.fake.phone, A, "n");
    old().sendThere(it.fake.phone, A, "n");
    await settle(100);
    if (may === "gone") {
      // It is no computer of the account to send to.
      expect(old().unsent).toMatchObject([{ id: A, movedOut: true }]);
      expect(it.texts()).toEqual([]);
      return;
    }
    expect(old().unsent).toEqual([]);
    expect(it.texts()).toEqual([["n", "Message 1"]]);
  });
}

test("one that was refused for another reason is not sent on", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.held[A] = "refused";
  await old().look();
  await settle(60_000);
  expect(old().unsent).toMatchObject([{ state: "dropped", error: NOT_ACCEPTED }]);
  expect(it.texts()).toEqual([]);
});

test("a message whose reason can't be read yet is not settled, and goes on once it can", async () => {
  const it = await account();
  send(it, A);
  await settle();
  const mail = it.fake.phone.mail!;
  let readable = false;
  it.fake.phone.mail = async (ask) => ask.ask === "stands" && !readable ? { [A]: { state: "busy", sessionGone: false } } : mail(ask);
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "refused" } }));
  movesOn(it);
  await old().look();
  await expect(old().kept(it.fake.phone, [A])).rejects.toMatchObject({ unsure: true });
  await settle(60_000);
  expect(old().unsent).toMatchObject([{ id: A, state: "waiting", error: null }]);
  readable = true;
  await old().look();
  await settle();
  expect(it.texts()).toEqual([["n", "Message 1"]]);
});

test("reading the conversation sends on a message whose computer never heard that its refusal was taken", async () => {
  const it = await account(BOTH);
  const talk = new Talk(it.fake.phone, "m", "s");
  await talk.open();
  await settle();
  void talk.send("Open a PR", [], A);
  await settle();
  expect(old().unsent).toMatchObject([{ id: A, state: "held" }]);
  // What the computer says once the account told it that the message ended.
  it.fake.answerCall("integrated_taken", (_, of) => ({ states: of.machine === "m" ? { [A]: "refused" } : {} }));
  movesOn(it);
  await talk.retry();
  await settle(5000);
  expect(talk.conversation.messages[A]).toBeUndefined();
  expect(old().unsent).toEqual([]);
  expect(there().unsent).toMatchObject([{ was: A, text: "Open a PR" }]);
  talk.close();
});

for (const [how, inAccount] of [["with its copy in the account", true], ["that only goes directly", false]] as const) {
  /** A message sent on to "n", which is connected and does not list the
      session yet. */
  const sentOn = async () => {
    const it = await account(UNLISTED);
    it.silent = true;
    it.fake.answerCall("integrated_send", (params, of) => {
      if (of.machine === "m") throw { message: "the session let go of that message before the agent took it" };
      it.sent.push(params);
    });
    send(it, A);
    await settle(400);
    it.silent = false;
    it.on = inAccount;
    it.onward.n = inAccount ? "collects" : "collects-none";
    movesOn(it);
    await old().look();
    await settle(5000);
    if (!inAccount) old().sendThere(it.fake.phone, A, "n");
    await settle(60_000);
    return it;
  };
  const copies = (it: Awaited<ReturnType<typeof account>>) => it.texts().filter(([machine]) => machine === "n");
  const copy = inAccount ? [["n", "Message 1"]] : [];

  test(`a message ${how} waits for the new computer to list its session`, async () => {
    const it = await sentOn();
    const [{ id }] = there().unsent;
    const waits = () => {
      expect(there().unsent).toMatchObject([{ id, was: A, state: "waiting", error: null, doubtful: false }]);
      expect(there().standing(id)).toEqual(inAccount ? { at: "account", take: true } : null);
      expect(copies(it)).toEqual(copy);
      expect(it.sent).toEqual([]);
    };
    waits();
    const shown: string[] = [];
    there().shown = { failed: () => shown.push("failed"), uncertain: () => shown.push("uncertain"), sending: () => shown.push("sending"), starting() {}, started() {}, readAgain() {} };
    // Time the computer is away does not count.
    it.fake.setSessions({ ...UNLISTED, machines: UNLISTED.machines.map((row) => ({ ...row, state: "asleep", follows: "synced" })) });
    await settle(60 * 60_000);
    it.fake.setSessions(UNLISTED);
    await settle(8 * 60_000);
    waits();
    expect(shown).toEqual([]);
    it.fake.setSessions(BOTH);
    await settle(5000);
    expect(it.sent.map(({ message }) => message)).toEqual([id]);
    expect(there().unsent).toMatchObject([{ id, state: "held" }]);
  });

  test(`a message ${how} can be taken back while the new computer does not list its session`, async () => {
    const it = await sentOn();
    const [message] = there().unsent;
    if (inAccount) expect(there().takeBackMailed(it.fake.phone, message.id)).toBe(true);
    else there().putBack({ id: message.id, text: message.text, images: [] } as unknown as Message);
    await settle(10_000);
    expect(there().unsent).toEqual([]);
    expect(there().text).toBe("Message 1");
    expect(copies(it)).toEqual([]);
    it.fake.setSessions(BOTH);
    await settle(60_000);
    expect(it.sent).toEqual([]);
  });

  test(`a message ${how} is not sent once the new computer has not listed its session for ten minutes`, async () => {
    const it = await sentOn();
    await settle(8 * 60_000);
    expect(there().unsent).toMatchObject([{ state: "waiting" }]);
    await settle(2 * 60_000);
    expect(there().unsent).toMatchObject([{ state: "failed", error: "That conversation is not open." }]);
    expect(copies(it)).toEqual([]);
    expect(it.sent).toEqual([]);
  });
}

test("messages sent on together wait ten minutes in all for a computer that does not list their session", async () => {
  const it = await account(GONE);
  for (const id of [A, B]) send(it, id);
  await settle(400);
  it.fake.setSessions(UNLISTED);
  movesOn(it);
  await old().look();
  await settle(9 * 60_000);
  expect(there().unsent.map(({ state }) => state)).toEqual(["waiting", "waiting"]);
  await settle(2 * 60_000);
  expect(there().unsent.map(({ state }) => state)).toEqual(["failed", "failed"]);
});

test("all that is written without internet is sealed at once, and the phone leaves it in the account with the app closed", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A); send(it, B); send(it, C);
  await settle(10);
  expect(it.of("seal").map((ask) => ask.ask === "seal" && [ask.message, ask.after])).toEqual([[A, null], [B, A], [C, B]]);
  expect(it.held).toEqual({});
  it.fails = null;
  it.system();
  expect(it.held).toEqual({ [A]: "waiting", [B]: "waiting", [C]: "waiting" });
});

/** The app is closed, `meanwhile` happens, and it is opened again. Answers
    every line the message A had from then on. */
async function closed(it: Awaited<ReturnType<typeof account>>, meanwhile: () => void) {
  const lines: (string | undefined)[] = [];
  const { restore } = Outbox.prototype;
  const restored = vi.spyOn(Outbox.prototype, "restore").mockImplementation(function (this: Outbox, ...given) {
    restore.apply(this, given);
    lines.push(this.standing(A)?.at);
  });
  await settle(400);
  const kept = it.words();
  meanwhile();
  await it.crash(kept);
  restored.mockRestore();
  lines.push(at(A));
  return lines;
}

test("what the phone left in the account with the app closed reads as sent from the first moment", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A); send(it, B);
  await settle(6000);
  expect(at(A)).toBe("offline");
  expect(await closed(it, () => { it.fails = null; it.system(); it.fails = "offline"; })).toEqual(["account", "account"]);
  expect(at(B)).toBe("account");
  expect(it.deposits()).toEqual([]);
  expect(it.held).toEqual({ [A]: "waiting", [B]: "waiting" });
  await settle(120_000);
  expect(at(A)).toBe("account");
});

test("a message the computer had by the time the phone asked is at the computer", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  expect(await closed(it, () => { it.fails = null; it.held[A] = "taken"; it.system(); })).toEqual(["computer", "computer"]);
  expect(it.sent).toEqual([]);
});

test.each([["expired", EXPIRED], ["computer-gone", COMPUTER_GONE], ["refused", NOT_ACCEPTED]] as const)(
  "a message that ended as %s with the app closed says so once it is opened", async (state, error) => {
    const it = await account();
    it.fails = "offline";
    send(it, A);
    await closed(it, () => { it.fails = null; it.held[A] = state; it.system(); });
    await settle();
    expect(outboxOf("m", "s").unsent).toMatchObject([{ id: A, state: "dropped", error }]);
  });

test("a message left there while the app was asleep reads as sent once it is shown, without asking the account", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle(6000);
  it.fails = null;
  it.system();
  it.fails = "offline";
  const before = it.deposits().length;
  document.dispatchEvent(new Event("visibilitychange"));
  await settle();
  expect(at(A)).toBe("account");
  expect(it.deposits()).toHaveLength(before);
});

test("a page that is left has the phone look at what still waits, without asking the account", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle();
  it.asks.length = 0;
  Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true });
  try {
    document.dispatchEvent(new Event("visibilitychange"));
    await settle();
    expect(it.asks).toEqual([{ ask: "said", messages: [A] }]);
  } finally {
    Reflect.deleteProperty(document, "visibilityState");
  }
});

test("a message taken back before anything left the phone is the user's at once, also without internet", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  // It is sealed, and no request with it has left.
  it.fake.phone.mail = async (ask) => ask.ask === "deposit" ? (it.asks.push(ask), "offline") : mail(ask);
  it.fails = "offline";
  send(it, A);
  await settle(100);
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await settle();
  expect(outboxOf("m", "s").text).toBe("Message 1");
  it.fails = null;
  it.system();
  expect(it.held).toEqual({});
});

test("a message the phone left there without the page knowing is taken back in the account", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle(100);
  it.fails = null;
  it.system();
  outboxOf("m", "s").takeBackMailed(it.fake.phone, A);
  await settle();
  expect(it.held).toEqual({ [A]: "taken-back" });
  expect(outboxOf("m", "s").text).toBe("Message 1");
});

test("a removed message is asked back at once, and put back it goes as another one", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A); send(it, B);
  await settle(100);
  const box = outboxOf("m", "s");
  await box.requestRemoval(it.fake.phone, B);
  await settle();
  expect(it.marks[B].back).toBe(true);
  it.fails = null;
  it.system();
  expect(it.held).toEqual({ [A]: "waiting" });
  box.undoRemoval(it.fake.phone);
  await settle(60_000);
  const again = box.unsent[1];
  expect(again).toMatchObject({ text: "Message 2", mail: { reached: "account" } });
  expect(again.id).not.toBe(B);
  expect(it.held).toEqual({ [A]: "waiting", [again.id]: "waiting" });
});

/** The words of every message that some agent gets: collected from the
    account, or sent directly. */
const got = (it: { held: Record<string, MailState>; sent: Record<string, unknown>[] }) => [...new Set([...Object.keys(it.held).filter((id) => it.held[id] === "taken" || it.held[id] === "waiting"), ...it.sent.map(({ message }) => message as string)])];

/** Removes `A` and undoes that at once. */
async function undone(it: Awaited<ReturnType<typeof account>>) {
  const box = outboxOf("m", "s");
  await box.requestRemoval(it.fake.phone, A);
  box.undoRemoval(it.fake.phone);
  return box;
}

test("a removed message the computer collected first comes back as the one it has", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.held[A] = "taken";
  const box = await undone(it);
  await settle(60_000);
  expect(box.unsent).toMatchObject([{ id: A, state: "held", text: "Message 1" }]);
  expect(at(A)).toBe("computer");
  expect(got(it)).toEqual([A]);
  // It is the agent's like any other once the history has it.
  box.reconcile([A], { taken: { [A]: "given" }, history: null, waiting: [] });
  expect(box.unsent).toEqual([]);
});

test("a removed message found collected before Undo comes back as the one the computer has", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.held[A] = "taken";
  const box = outboxOf("m", "s");
  await box.requestRemoval(it.fake.phone, A);
  await settle(100);
  expect(it.files.has(A)).toBe(false);
  box.undoRemoval(it.fake.phone);
  await settle(60_000);
  expect(box.unsent).toMatchObject([{ id: A, state: "held" }]);
  expect(got(it)).toEqual([A]);
});

for (const [claimed, end] of [[true, "the computer collected it"], [false, "it was taken back"]] as const) {
  for (const closed of [false, true]) test(`with the account out of reach a message whose removal is undone waits, and ${end}${closed ? ", with the app closed in between" : ""}`, async () => {
    const it = await account();
    send(it, A);
    await settle();
    it.fails = "offline";
    const box = await undone(it);
    await settle(20_000);
    expect(box.unsent).toMatchObject([{ id: A, state: "waiting", text: "Message 1" }]);
    expect(box.standing(A)).toEqual({ at: "offline", take: true });
    // Not even straight to its computer, which is back.
    it.fake.setSessions(HERE);
    await settle(20_000);
    expect(it.sent).toEqual([]);
    expect(it.of("seal")).toHaveLength(1);
    if (closed) await it.reopen();
    await settle(5000);
    expect(it.sent).toEqual([]);
    expect(outboxOf("m", "s").unsent).toMatchObject([{ id: A, state: "waiting", text: "Message 1" }]);
    if (claimed) it.held[A] = "taken";
    it.fails = null;
    await settle(120_000);
    const [now, ...more] = outboxOf("m", "s").unsent;
    expect(more).toEqual([]);
    expect(now).toMatchObject({ state: "held", text: "Message 1" });
    expect(now.id === A).toBe(claimed);
    expect(it.held[A]).toBe(claimed ? "taken" : "taken-back");
    expect(got(it)).toEqual([now.id]);
  });
}

test("a computer that is still collecting a removed message is waited for", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  let collecting = true;
  it.fake.phone.mail = async (ask) => ask.ask === "takeBack" && collecting ? "waiting" : mail(ask);
  send(it, A);
  await settle();
  const box = await undone(it);
  await settle(10_000);
  expect(box.unsent).toMatchObject([{ id: A, state: "waiting" }]);
  it.held[A] = "taken";
  collecting = false;
  await settle(60_000);
  expect(box.unsent).toMatchObject([{ id: A, state: "held" }]);
});

test("an app that ends as a removal is undone sends the words once", async () => {
  const it = await account();
  const outgoing = it.fake.phone.outgoing!;
  const worlds: World[] = [];
  const mail = it.fake.phone.mail!;
  it.fake.phone.outgoing = async (next) => { const answer = await outgoing(next); if (next !== undefined) worlds.push(it.world()); return answer; };
  it.fake.phone.mail = async (ask) => { worlds.push(it.world()); const answer = await mail(ask); worlds.push(it.world()); return answer; };
  send(it, A);
  await settle();
  const box = await undone(it);
  worlds.length = 0;
  await settle(60_000);
  expect(box.unsent).toMatchObject([{ text: "Message 1", mail: { reached: "account" } }]);
  // Until the undo is on the disk, the message is still removed there.
  const kept = worlds.filter(({ words }) => JSON.parse(words!).boxes[0].unsent.length > 0);
  expect(kept.length).toBeGreaterThan(4);
  for (const world of [...worlds]) {
    const texts = kept.includes(world) ? ["Message 1"] : [];
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    await settle();
    const again = await account(GONE, world);
    await settle(120_000);
    expect(outboxOf("m", "s").unsent.map(({ text }) => text)).toEqual(texts);
    expect(again.texts()).toEqual(texts.map((text) => ["m", text]));
  }
});

test("a message whose removal is undone while it is sealed keeps its sealed file until the account answers", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  let sealed = () => {};
  const holds = new Promise<void>((resolve) => { sealed = resolve; });
  it.fake.phone.mail = async (ask) => { const answer = await mail(ask); if (ask.ask === "seal" && ask.message === B) { await holds; it.system(); } return answer; };
  send(it, A); send(it, B);
  await settle();
  const box = outboxOf("m", "s");
  await box.requestRemoval(it.fake.phone, B);
  expect(box.unsent).toHaveLength(1);
  box.undoRemoval(it.fake.phone);
  sealed();
  await settle(60_000);
  expect(it.held[B]).toBe("taken-back");
  expect(it.texts()).toEqual([["m", "Message 1"], ["m", "Message 2"]]);
  expect(box.unsent).toHaveLength(2);
});

test("one the computer lets go of since it was asked back keeps its words", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.held[A] = "taken";
  const box = await undone(it);
  await settle(100);
  const withdrawn = { type: "message", message: A, state: "withdrawn", error: null, text: null, images: [] } as never;
  box.heard(withdrawn);
  box.heard(withdrawn);
  expect(box.unsent).toMatchObject([{ id: A, state: "dropped", text: "Message 1", spent: true }]);
});

test("a message whose removal is undone can be taken back or removed again before the account answers", async () => {
  for (const how of ["back", "remove"] as const) {
    const it = await account();
    send(it, A);
    await settle();
    it.fails = "offline";
    const box = await undone(it);
    await settle(100);
    if (how === "back") box.takeBackMailed(it.fake.phone, A);
    else await box.requestRemoval(it.fake.phone, A);
    it.fails = null;
    await settle(60_000);
    expect(box.unsent).toEqual([]);
    expect(box.text).toBe(how === "back" ? "Message 1" : "");
    expect(it.held).toEqual({ [A]: "taken-back" });
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    await settle();
  }
});

test("all that ended here is asked back at once, though the account does not answer", async () => {
  const it = await account(HERE);
  it.fails = "offline";
  it.fake.answerCall("integrated_send", () => { throw { message: "it is too large" }; });
  send(it, A); send(it, B);
  await settle(100);
  expect(outboxOf("m", "s").unsent.map(({ state }) => state)).toEqual(["failed", "failed"]);
  expect([it.marks[A].back, it.marks[B].back]).toEqual([true, true]);
  it.fails = null;
  it.system();
  expect(Object.values(it.held)).not.toContain("waiting");
});

test("nothing written behind an image the computer does not take there is sealed until the image went", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  void outboxOf("m", "s").send(it.fake.phone, B, "Look", [{ mediaType: "image/png", data: "aa" }], 0);
  send(it, C);
  await settle(100);
  expect(it.of("seal").map((ask) => ask.ask === "seal" && ask.message)).toEqual([A, B]);
});

const HOUR = 60 * 60_000;
const DAY = 24 * HOUR;
const box = () => outboxOf("m", "s");
/** The phone sleeps until `ms` after the messages were written, and looks. */
const wakes = async (ms: number) => { vi.setSystemTime(NOW + ms); await settle(20_000); };
const direct = (it: { fake: ReturnType<typeof fakePhone> }, how: () => unknown) => it.fake.answerCall("integrated_send", how);
const lost = () => { throw { message: "lost", unsure: true }; };

test("a message that never left the phone in three days is not sent, and its words stay", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle(6000);
  await wakes(3 * DAY - 60_000);
  expect(at(A)).toBe("offline");
  // The phone knows that no request got anywhere.
  it.marks[A].tried = false;
  await wakes(3 * DAY);
  expect(box().unsent).toMatchObject([{ id: A, text: "Message 1", state: "dropped", error: EXPIRED, doubtful: false }]);
  expect(box().standing(A)).toBeNull();
  it.fails = null;
  it.fake.setSessions(HERE);
  it.system();
  await settle(120_000);
  expect(it.held).toEqual({});
  expect(it.sent).toEqual([]);
});

test("one that may have reached the account is said to be not sent only once the account says so", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle(6000);
  await wakes(3 * DAY);
  expect(at(A)).toBe("offline");
  expect(box().unsent[0].state).not.toBe("dropped");
  it.fails = null;
  await settle(20_000);
  expect(it.held).toEqual({ [A]: "taken-back" });
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: EXPIRED }]);
});

test("one that waited in the account for three days ends there, and what was written later goes on", async () => {
  const it = await account();
  send(it, A);
  await settle();
  vi.setSystemTime(NOW + DAY);
  send(it, B);
  await settle();
  // The account's clock is behind, so it has A waiting still.
  await wakes(3 * DAY);
  expect(it.held).toEqual({ [A]: "taken-back", [B]: "waiting" });
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: EXPIRED }, { id: B, error: null }]);
  expect(at(B)).toBe("account");
  it.fake.setSessions(HERE);
  await settle(5000);
  expect(it.sent.map(({ message }) => message)).toEqual([B]);
});

test("the time the account names counts, for the line and for the end", async () => {
  const it = await account();
  const mail = it.fake.phone.mail!;
  const expires = NOW + 3 * DAY - 2 * HOUR;
  it.fake.phone.mail = async (ask) => {
    const answer = await mail(ask);
    if (ask.ask === "stands" && answer) for (const stand of Object.values(answer as Record<string, MailStand>)) if (stand.state === "waiting") stand.expires = expires;
    return answer;
  };
  send(it, A);
  await wakes(DAY - 60_000);
  expect(box().drops(A, NOW + DAY - 1)).toBeNull();
  await wakes(DAY);
  const clock = new Intl.DateTimeFormat([], { hour: "2-digit", minute: "2-digit" }).format(expires);
  expect(box().drops(A, Date.now())).toMatch(new RegExp(` at ${clock}$`));
  await it.reopen();
  expect(box().drops(A, Date.now())).toMatch(new RegExp(` at ${clock}$`));
  await wakes(3 * DAY - 2 * HOUR);
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: EXPIRED }]);
  expect(box().drops(A, Date.now())).toBeNull();
});

test("one the computer took in its last moment is the computer's", async () => {
  const it = await account();
  send(it, A);
  await settle();
  it.silent = true;
  it.held[A] = "taken";
  await wakes(3 * DAY);
  it.silent = false;
  await settle(20_000);
  expect(at(A)).toBe("computer");
  expect(box().drops(A, Date.now())).toBeNull();
});

test("an app opened after three days ends what waited, and sends none of it to a computer that is there", async () => {
  const it = await account();
  it.fails = "offline";
  send(it, A);
  await settle(6000);
  it.fails = null;
  vi.setSystemTime(NOW + 4 * DAY);
  it.fake.setSessions(HERE);
  await it.reopen();
  await settle(20_000);
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: EXPIRED }]);
  expect(it.sent).toEqual([]);
  expect(Object.values(it.held)).not.toContain("waiting");
});

test("an image, which waits only on the phone, ends after three days as well and holds nothing up", async () => {
  const it = await account();
  await box().asksLeaves(it.fake.phone);
  void box().send(it.fake.phone, A, "Look", [{ mediaType: "image/png", data: "aa" }], 0);
  await settle();
  vi.setSystemTime(NOW + DAY);
  send(it, B);
  await settle();
  expect(it.held).toEqual({});
  await wakes(3 * DAY);
  expect(box().unsent[0]).toMatchObject({ id: A, state: "dropped", error: EXPIRED });
  expect(box().unsent[0].images).toHaveLength(1);
  expect(it.held).toEqual({ [B]: "waiting" });
});

/** A message that went straight to the computer, whose answer was lost, on
    a phone that has not reached it for three days. */
async function unheard() {
  const it = await account(HERE);
  direct(it, lost);
  send(it, A);
  await settle(100);
  it.fake.setSessions(GONE);
  it.held[A] = "expired";
  await wakes(3 * DAY);
  return it;
}

test("one the computer may have is not said to be dropped nor not sent while the computer is away", async () => {
  await unheard();
  expect(box().unsent[0].state).not.toBe("dropped");
  expect(box().standing(A)).toMatchObject({ at: "unseen" });
  expect(box().drops(A, Date.now())).toBeNull();
  expect(box().drops(A, NOW + 2 * DAY)).toBeNull();
});

test("one the computer never got ends once the computer says so, and is not sent then", async () => {
  const it = await unheard();
  const calls = () => it.fake.calls.filter(({ method }) => method === "integrated_send").length;
  const before = calls();
  it.fake.setSessions(HERE);
  await settle(20_000);
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: EXPIRED, doubtful: false }]);
  expect(calls()).toBe(before);
});

test("one the computer gave its agent is not said to be not sent", async () => {
  const it = await unheard();
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "given" } }));
  it.fake.setSessions(HERE);
  await settle(20_000);
  expect(box().unsent.filter(({ state }) => state === "dropped")).toEqual([]);
});

test("a computer that does not say what it has of one leaves that open", async () => {
  const it = await unheard();
  it.fake.answerCall("integrated_taken", () => { throw { message: "unknown method" }; });
  it.fake.setSessions(HERE);
  await settle(20_000);
  const [message] = box().unsent;
  expect(message.error).not.toBe(EXPIRED);
  expect(message.doubtful).toBe(true);
});

test("a computer that finds one too old ends it as one that waited too long", async () => {
  const it = await account();
  it.on = false;
  send(it, A);
  await settle();
  direct(it, () => { vi.setSystemTime(NOW + 3 * DAY); throw { message: "the message is too old to be taken", refused: true }; });
  vi.setSystemTime(NOW + 3 * DAY - 10_000);
  it.fake.setSessions(HERE);
  await settle(5000);
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: EXPIRED }]);
});

test("one so old that the account may have forgotten it was taken is asked of the computer", async () => {
  const it = await account();
  send(it, A);
  await settle();
  delete it.held[A];
  it.fails = "expired";
  it.fake.answerCall("integrated_snapshot", () => { throw { message: AWAY }; });
  await wakes(31 * DAY);
  expect(box().unsent[0].state).not.toBe("dropped");
  expect(at(A)).toBe("unseen");
  it.fake.answerCall("integrated_snapshot", () => ({ run: "r", instance: "i", messages: [] }));
  it.fake.answerCall("integrated_taken", () => ({ states: { [A]: "given" } }));
  it.fake.setSessions(HERE);
  await settle(20_000);
  expect(box().unsent.filter(({ state }) => state === "dropped")).toEqual([]);
  expect(it.sent).toEqual([]);
});

test("one that goes on to the computer its session moved to ends after three days too", async () => {
  const it = await account();
  send(it, A);
  await settle();
  movesOn(it);
  it.onward.n = "later";
  await old().look();
  await settle();
  expect(at(A)).toBe("onward");
  await wakes(3 * DAY);
  await settle(60_000);
  expect([...old().unsent, ...there().unsent]).toMatchObject([{ id: A, state: "dropped", error: EXPIRED }]);
  expect(it.texts()).toEqual([]);
});

/** The computer can't be asked, or says what it has of the messages. */
const unreachable = (it: { fake: ReturnType<typeof fakePhone> }) => it.fake.answerCall("integrated_snapshot", () => { throw { message: AWAY }; });
async function answers(it: { fake: ReturnType<typeof fakePhone> }, states: Record<string, string>) {
  it.fake.answerCall("integrated_snapshot", () => ({ run: "r", instance: "i", messages: [] }));
  it.fake.answerCall("integrated_taken", () => ({ states }));
  it.fake.setSessions(HERE);
  await settle(20_000);
}

const FORGOTTEN: [string, (it: Awaited<ReturnType<typeof account>>) => Promise<void>][] = [
  ["what the phone kept of it as the app ended", async (it) => {
    it.fails = "offline";
    send(it, A);
    await settle(6000);
    it.marks[A] = { tried: true, back: true, said: "expired" };
    vi.setSystemTime(NOW + 31 * DAY);
    await it.reopen();
  }],
  ["a sealed file that went before the page kept the doubt", async (it) => {
    it.fails = "offline";
    send(it, A);
    await settle(6000);
    it.files.delete(A);
    delete it.marks[A];
    vi.setSystemTime(NOW + 31 * DAY);
    await it.reopen();
  }],
  ["how the account says it stands", async (it) => {
    send(it, A);
    await settle();
    it.held[A] = "expired";
    await wakes(31 * DAY);
  }],
  ["a removal that is undone", async (it) => {
    it.fails = "offline";
    send(it, A);
    await settle(6000);
    vi.setSystemTime(NOW + 31 * DAY);
    box().remove(A);
    it.fails = "expired";
    box().undoRemoval(it.fake.phone);
    await settle(5000);
  }],
];

test.each(FORGOTTEN)("one the account may have forgotten was taken is never said to be not sent: %s", async (_, comes) => {
  const it = await account();
  unreachable(it);
  await comes(it);
  await settle(20_000);
  expect(box().unsent).toMatchObject([{ id: A, state: "waiting", doubtful: true }]);
  expect(at(A)).toBe("unseen");
  await answers(it, { [A]: "given" });
  expect(box().unsent.filter(({ state }) => state === "dropped")).toEqual([]);
  expect(it.sent).toEqual([]);
});

test("one the account may have forgotten was taken comes back only once the computer said so", async () => {
  const it = await account();
  unreachable(it);
  let away = true;
  it.fake.answerCall("integrated_withdraw", () => { if (away) throw { message: AWAY }; });
  send(it, A);
  await settle();
  vi.setSystemTime(NOW + 31 * DAY);
  it.fails = "expired";
  box().takeBackMailed(it.fake.phone, A);
  await settle(5000);
  expect(at(A)).toBe("unsure");
  expect(box().text).toBe("");
  away = false;
  await settle(60_000);
  expect(box().text).toBe("Message 1");
});

test("the sealed file of one that is not known goes only once the page kept that", async () => {
  const it = await account();
  unreachable(it);
  send(it, A);
  await settle();
  const outgoing = it.fake.phone.outgoing!;
  it.fake.phone.outgoing = async (next) => { if (next !== undefined) throw new Error("no room"); return outgoing(next); };
  it.held[A] = "expired";
  await wakes(31 * DAY);
  expect(at(A)).toBe("unseen");
  expect(it.files.has(A)).toBe(true);
  it.fake.phone.outgoing = outgoing;
  await settle(5000);
  expect(it.files.has(A)).toBe(false);
  expect(JSON.parse(it.words()!).boxes[0].unsent).toMatchObject([{ id: A, doubtful: true }]);
});

test("a take-back the account does not take leaves open whether it got there, until the computer says", async () => {
  for (const [states, left] of [[{}, [{ state: "dropped", error: EXPIRED }]], [{ [A]: "given" }, []]] as const) {
    const it = await account();
    unreachable(it);
    it.fails = "offline";
    send(it, A);
    await settle(6000);
    it.fails = "unfit";
    await wakes(3 * DAY);
    expect(box().unsent).toMatchObject([{ id: A, state: "waiting" }]);
    expect(at(A)).toBe("unseen");
    await answers(it, states);
    expect(box().unsent).toMatchObject(left);
    expect(it.sent).toEqual([]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    vi.setSystemTime(NOW);
  }
});

test("one the account took no more word of after a try it did not answer is not said to be not sent", async () => {
  const it = await account();
  unreachable(it);
  it.fails = "offline";
  send(it, A);
  await settle(6000);
  it.fails = "unfit";
  await settle(60_000);
  expect(box().unsent[0].mail).toBeUndefined();
  await wakes(2 * DAY);
  expect(box().drops(A, Date.now())).toBeNull();
  await it.reopen();
  await wakes(3 * DAY);
  expect(box().unsent).toMatchObject([{ id: A, state: "waiting" }]);
  expect(at(A)).toBe("unseen");
});

test("one the account refused at its first try never got there, and is not sent", async () => {
  const it = await account();
  unreachable(it);
  it.fails = "unfit";
  send(it, A);
  await settle(6000);
  await wakes(3 * DAY);
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: EXPIRED }]);
});

test("one the app closed on before it was sealed is not sent only where the phone has no trace of it", async () => {
  const unsealed = JSON.stringify({ version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: A, text: "Message 1", images: [], state: "sending", error: null, alike: 0, doubtful: false, asked: false, at: NOW, mail: { reached: "phone" } }] }] });
  for (const trace of [false, true]) {
    const it = await account();
    unreachable(it);
    it.fails = "unfit";
    if (trace) { it.files.add(A); it.marks[A] = { tried: true }; }
    vi.setSystemTime(NOW + 3 * DAY);
    await it.crash(unsealed);
    await settle(20_000);
    if (trace) expect(at(A)).toBe("unseen");
    else expect(box().unsent).toMatchObject([{ id: A, text: "Message 1", state: "dropped", error: EXPIRED }]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    vi.setSystemTime(NOW);
  }
});

test("one so old that the phone kept no trace of it is not said to be not sent nor given back", async () => {
  for (const back of [false, true]) {
    const unsealed = JSON.stringify({ version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: A, text: "Message 1", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false, at: NOW, mail: { reached: "phone", ...(back ? { back } : {}) } }] }] });
    const it = await account();
    unreachable(it);
    it.fake.answerCall("integrated_withdraw", () => { throw { message: AWAY }; });
    vi.setSystemTime(NOW + 36 * DAY);
    await it.crash(unsealed);
    await settle(20_000);
    expect(at(A), `${back}`).toBe(back ? "unsure" : "unseen");
    expect(box().text, `${back}`).toBe("");
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    vi.setSystemTime(NOW);
  }
});

test("one the account does not confirm it took back is asked of the computer, and only then the user's", async () => {
  for (const comes of ["sealed", "in the account", "file gone", "deposit refused later"] as const) {
    const it = await account();
    let reached = false;
    const asked: unknown[] = [];
    it.fake.answerCall("integrated_withdraw", (params) => { if (!reached) throw { message: AWAY }; asked.push(params); });
    if (comes !== "in the account") it.fails = "offline";
    send(it, A);
    await settle(6000);
    if (comes === "file gone") it.files.delete(A);
    it.fails = "unfit";
    if (comes === "deposit refused later") {
      await settle(60_000);
      expect(box().unsent[0].mail, comes).toBeUndefined();
    }
    expect(box().takeBackMailed(it.fake.phone, A), comes).toBe(true);
    await settle(5000);
    expect(box().standing(A), comes).toEqual({ at: "unsure", take: false });
    expect(box().text, comes).toBe("");
    await it.reopen();
    await settle(5000);
    expect(box().standing(A), comes).toEqual({ at: "unsure", take: false });
    expect(box().text, comes).toBe("");
    reached = true;
    await settle(60_000);
    expect(asked, comes).toEqual([{ message: A, signed: { from: "phone", written: NOW / 1000 } }]);
    expect(box().text, comes).toBe("Message 1");
    expect(box().unsent, comes).toEqual([]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    vi.setSystemTime(NOW);
  }
});

test("one the page never kept as sealed comes back at once only where the phone has no trace of it", async () => {
  const unsealed = JSON.stringify({ version: 1, boxes: [{ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: A, text: "Message 1", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false, at: NOW, mail: { reached: "phone", back: true } }] }] });
  for (const trace of [false, true]) {
    const it = await account();
    it.fails = "unfit";
    if (trace) { it.files.add(A); it.marks[A] = { tried: true }; }
    it.fake.answerCall("integrated_withdraw", () => { throw { message: "no such message", refused: true }; });
    await it.crash(unsealed);
    await settle(1000);
    expect(box().text, `${trace}`).toBe(trace ? "" : "Message 1");
    if (trace) {
      expect(at(A)).toBe("unsure");
      // The computer does not know it, and it may come there yet.
      it.fake.setSessions(HERE);
      await settle(120_000);
      expect([at(A), box().text]).toEqual(["unsure", ""]);
      await wakes(3 * DAY);
      await settle(60_000);
      expect(box().text).toBe("Message 1");
    }
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
    vi.setSystemTime(NOW);
  }
});

const PICTURES = ["aa", "bb"].map((data) => ({ mediaType: "image/png", data }));
const sendPictures = (it: { fake: ReturnType<typeof fakePhone> }, id: string, text = "Look") => void outboxOf("m", "s").send(it.fake.phone, id, text, PICTURES, 0);
const takesPictures = (it: Around) => { (it as unknown as { pictures: boolean }).pictures = true; };

test("a message with images is left in the account in its order, with or without words", async () => {
  const it = await account(GONE, undefined, takesPictures);
  sendPictures(it, A, ""); send(it, B);
  await settle();
  expect(it.held).toEqual({ [A]: "waiting", [B]: "waiting" });
  expect(it.deposits()).toEqual([A, B]);
  expect(it.of("seal")[0]).toMatchObject({ message: A, images: PICTURES });
  expect(at(A)).toBe("account");
  await it.reopen();
  await settle();
  expect(at(A)).toBe("account");
  expect(box().unsent[0].images).toEqual(PICTURES);
  expect(it.sent).toEqual([]);
});

test("images that go only directly keep no words behind them out of the account once they went", async () => {
  const it = await account(HERE);
  await box().asksLeaves(it.fake.phone);
  sendPictures(it, A);
  await settle();
  expect(box().leaves).toBe(true);
  expect(it.sent).toMatchObject([{ message: A, images: PICTURES }]);
  send(it, B);
  await settle();
  expect(it.deposits()).toContain(B);
});

test("while images are on their way it says how many are there, and can be taken back", async () => {
  const it = await account(GONE, undefined, takesPictures);
  let done = () => {};
  it.uploads = { done: new Promise((resolve) => { done = resolve; }), sent: 0, of: 2 };
  sendPictures(it, A);
  await settle(600);
  expect(box().standing(A)).toEqual({ at: "sending", take: true, images: { sent: 0, of: 2 } });
  it.uploads.sent = 1;
  await settle(600);
  expect(box().standing(A)).toEqual({ at: "sending", take: true, images: { sent: 1, of: 2 } });
  box().takeBackMailed(it.fake.phone, A);
  await settle();
  expect(box().text).toBe("Look");
  expect(box().images).toEqual(PICTURES);
  it.uploads = null;
  done();
  await settle();
  expect(box().unsent).toEqual([]);
  expect(Object.values(it.held)).not.toContain("waiting");
  const asked = it.of("sent").length;
  await settle(5000);
  expect(it.of("sent")).toHaveLength(asked);
});

test("a message with an image the phone can't read is not sent, and goes again as another", async () => {
  const it = await account(GONE, undefined, takesPictures);
  it.fails = "unreadable";
  sendPictures(it, A);
  await settle();
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: UNREADABLE, images: PICTURES, doubtful: false }]);
  expect(box().idFor("Look", PICTURES)).not.toBe(A);
  expect(it.files.has(A)).toBe(false);
});

test("a message with an image the computer can't read says so", async () => {
  const it = await account(GONE, undefined, takesPictures);
  sendPictures(it, A);
  await settle();
  it.held[A] = "refused";
  it.unreadable = true;
  await box().look();
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: UNREADABLE, images: PICTURES }]);
});

test("a message of words alone the computer can't read says it was refused", async () => {
  const it = await account(GONE);
  void box().send(it.fake.phone, A, "Look", [], 0);
  await settle();
  expect(it.held[A]).toBe("waiting");
  it.held[A] = "refused";
  it.unreadable = true;
  await box().look();
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", error: NOT_ACCEPTED, images: [] }]);
});

test("a sealed message the page lost comes back with its images, and without them waits for the account", async () => {
  for (const missingImages of [false, true]) {
    const it = await account(GONE, undefined, (it) => {
      takesPictures(it);
      const mail = it.fake.phone.mail!;
      it.fake.phone.mail = async (ask) => {
        const answer = await mail(ask);
        return ask.ask === "orphans" && missingImages ? (answer as MailOrphan[]).map((orphan) => ({ ...orphan, images: [], missingImages })) : answer;
      };
    });
    it.fails = "offline";
    sendPictures(it, A, "");
    await settle();
    await it.crash(null);
    expect(box().unsent).toMatchObject([{ id: A, text: "", images: missingImages ? [] : PICTURES, state: "waiting" }]);
    it.fake.setSessions(HERE);
    it.fails = null;
    await settle(65_000);
    expect(it.held).toEqual({ [A]: "waiting" });
    // It never goes to the computer as words alone.
    if (missingImages) expect(it.sent).toEqual([]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("an app that ends as a message is sealed holds its words and images once", async () => {
  for (const drafted of ["the same", "other words", "another image"]) {
    const it = await account(GONE, undefined, takesPictures);
    it.fails = "offline";
    box().text = drafted === "other words" ? "Look here" : "Look ";
    box().images = drafted === "another image" ? [PICTURES[0]] : [...PICTURES];
    await settle(400);
    const before = it.words();
    expect(JSON.parse(before!).boxes[0].images).not.toEqual([]);
    box().text = "";
    box().images = [];
    sendPictures(it, A);
    await settle();
    expect(it.files.has(A)).toBe(true);
    await it.crash(before);
    expect(box().unsent, drafted).toMatchObject([{ id: A, text: "Look", images: PICTURES }]);
    expect([box().text, box().images.length], drafted).toEqual(drafted === "the same" ? ["", 0] : drafted === "other words" ? ["Look here", 2] : ["Look ", 1]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("words whose images are lost say so in the composer", async () => {
  for (const how of ["put back", "taken back"]) {
    const it = await account(GONE, undefined, (it) => {
      takesPictures(it);
      const mail = it.fake.phone.mail!;
      it.fake.phone.mail = async (ask) => {
        const answer = await mail(ask);
        return ask.ask === "orphans" ? (answer as MailOrphan[]).map((orphan) => ({ ...orphan, images: [], missingImages: true })) : answer;
      };
    });
    it.fake.answerCall("integrated_withdraw", () => null);
    it.fails = "offline";
    sendPictures(it, A);
    await settle();
    await it.crash(null);
    expect(box().attachments.needsReattachment, how).toBe(false);
    it.fails = null;
    if (how === "taken back") {
      it.fake.setSessions(HERE);
      box().takeBackMailed(it.fake.phone, A);
      await settle(20_000);
    } else box().putBack({ id: A, text: "Look", images: [] } as unknown as Message);
    expect(box().text, how).toBe("Look");
    expect([box().attachments.failed, box().attachments.problem], how).toEqual([true, NO_IMAGE]);
    for (const stop of stops.splice(0)) stop();
    clearOutboxes();
  }
});

test("the images of a session that is gone are asked back from the account", async () => {
  const it = await account(GONE, undefined, takesPictures);
  sendPictures(it, A);
  await settle();
  box().forgetImages();
  await settle();
  expect(it.held).toEqual({ [A]: "taken-back" });
  expect(box().unsent).toMatchObject([{ id: A, state: "dropped", images: [] }]);
});

test("a message sent on asks for a computer that takes images", async () => {
  const it = await account(GONE, undefined, takesPictures);
  sendPictures(it, A);
  await settle();
  it.held[A] = "refused";
  it.moved = "n";
  it.onward.n = "collects";
  await box().look();
  await settle(100);
  expect(it.of("onward")).toEqual([{ ask: "onward", machine: "n", images: true, missing: false, hops: 0 }]);
  expect(outboxOf("n", "s").unsent).toMatchObject([{ text: "Look", images: PICTURES, was: A }]);
});

