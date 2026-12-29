import { flushSync } from "svelte";
import { refusal, restoredCommands, type Ask, type Run } from "../../src/commandRuns";
import { commandsOf, followCommands } from "../../src/commands.svelte";
import { clearOutboxes, followOutgoing, outboxOf, outgoing } from "../../src/outbox.svelte";
import type { PhoneCommandState, SessionsList } from "../../src/phone";
import { CI, FOLDER, gone, NOT_RUN, offer, offeringList } from "../commands";
import { STUDIO } from "../lists";
import { fakePhone } from "./fakePhone";

let stops: (() => void)[] = [];
afterEach(() => { for (const stop of stops) stop(); stops = []; clearOutboxes(); vi.useRealTimers(); });

const ASK: Ask = { offer: `offer-${CI}`, block: "b1", command: CI, folder: FOLDER };

/** A phone with a disk that keeps what is written, as `disk.words`. */
async function ready({ words = null as string | null, list = offeringList() as SessionsList | null, save = undefined as (() => Promise<void>) | undefined } = {}) {
  const fake = fakePhone();
  const disk = { words, order: [] as string[] };
  fake.phone.outgoing = async (next?: string) => {
    if (next === undefined) return disk.words;
    await save?.();
    disk.words = next;
    disk.order.push("saved");
    return null;
  };
  let live = $state.raw(list);
  await fake.phone.conversationFollow(STUDIO, "rel");
  stops.push(followOutgoing(fake.phone, () => live), followCommands(fake.phone, () => live));
  await vi.waitFor(() => expect(outgoing.ready).toBe(true));
  const store = commandsOf(STUDIO, "rel");
  const sent = () => fake.calls.filter(({ method }) => method === "phone_command_run");
  const asked = () => fake.calls.filter(({ method }) => method === "phone_command_state").map(({ params }) => params.id);
  const move = (next: SessionsList) => { live = next; flushSync(); };
  return { fake, disk, store, sent, asked, move };
}

const kept = (disk: { words: string | null }): Run[] => JSON.parse(disk.words!).boxes[0].commands.runs;

it("is on the phone's disk, whole, before it is sent, and names only the id, the offer and the folder", async () => {
  const { fake, disk, store, sent } = await ready();
  let before: Run[] = [];
  fake.answerCall("phone_command_run", () => { before = kept(disk); return { state: "running", reason: null }; });
  await store.start(fake.phone, ASK, false);
  expect(before).toMatchObject([{ ...ASK, phase: "going" }]);
  expect(sent().map(({ params }) => params)).toEqual([{ id: before[0].id, offer: ASK.offer, folder: FOLDER }]);
  expect(before[0].id).toMatch(/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/);
  expect(store.runs).toMatchObject([{ phase: "taken" }]);
});

it("is not sent where the phone could not keep it", async () => {
  const { fake, store, sent } = await ready({ save: async () => { throw new Error("full"); } });
  await store.start(fake.phone, ASK, false);
  expect(sent()).toEqual([]);
  expect(store.runs).toMatchObject([{ phase: "refused", why: "unsaved" }]);
});

it("is not sent once the phone left the account", async () => {
  let save = () => {};
  const { fake, store, sent } = await ready({ save: () => new Promise<void>((resolve) => { save = resolve; }) });
  const starting = store.start(fake.phone, ASK, false);
  await vi.waitFor(() => expect(store.runs).toHaveLength(1));
  clearOutboxes();
  save();
  await starting;
  expect(sent()).toEqual([]);
});

it("asks for a lost reply, and sends nothing again", async () => {
  const { fake, store, sent, asked } = await ready();
  fake.answerCall("phone_command_run", () => { throw { message: "The connection closed.", unsure: true }; });
  let answers = 0;
  fake.answerCall("phone_command_state", () => { answers += 1; if (answers === 1) throw { message: "The connection closed.", unsure: true }; return NOT_RUN(null); });
  await store.start(fake.phone, ASK, false);
  const { id } = store.runs[0];
  // A question that failed on the way is no answer.
  await vi.waitFor(() => expect(answers).toBe(1));
  expect(store.runs[0].phase).toBe("lost");
  await vi.waitFor(() => expect(store.runs).toMatchObject([{ phase: "refused", why: "never" }]), { timeout: 5000 });
  expect(asked()).toEqual([id, id]);
  expect(sent()).toHaveLength(1);
});

it("a run on its way as the app ended is asked for once its computer is back", async () => {
  const run: Run = { ...ASK, id: "11111111-1111-4111-8111-111111111111", at: Date.now(), phase: "going" };
  const words = JSON.stringify({ version: 1, start: {}, boxes: [{ machine: STUDIO, token: "rel", text: "", images: [], unsent: [], doubts: [], missingImages: false, commands: { runs: [run], offers: null } }] });
  const { fake, store, sent, asked, move } = await ready({ words, list: gone() });
  expect(store.runs).toMatchObject([{ id: run.id, phase: "lost" }]);
  await store.start(fake.phone, ASK, false);
  expect(store.runs).toHaveLength(1);
  expect(asked()).toEqual([]);
  fake.answerCall("phone_command_state", () => ({ state: "ended", reason: null }));
  move(offeringList());
  await vi.waitFor(() => expect(store.runs).toEqual([]));
  expect(asked()).toEqual([run.id]);
  expect(sent()).toEqual([]);
});

it("can't be told of once its computer left the account", async () => {
  const { fake, store, move } = await ready();
  fake.answerCall("phone_command_run", () => { throw { message: "x", unsure: true }; });
  fake.answerCall("phone_command_state", () => { throw { message: "x", unsure: true }; });
  await store.start(fake.phone, ASK, false);
  move({ ...offeringList(), machines: [] });
  expect(store.runs[0].phase).toBe("unknown");
});

const DAY = 24 * 60 * 60 * 1000;
const past = (days: number, over: Partial<Run> = {}): Run => ({ ...ASK, id: `11111111-1111-4111-8111-${String(days).padStart(12, "0")}`, at: Date.now() - days * DAY, phase: "lost", ...over });
const disk = (runs: Run[], over = {}) => JSON.stringify({ version: 1, start: {}, boxes: [{ machine: STUDIO, token: "rel", text: "", images: [], unsent: [], doubts: [], missingImages: false,
  commands: { runs, offers: { conversation: "c", run: null, folder: FOLDER, offers: [offer(CI)] }, away: ["x"], ...over } }] });

it("is asked about for 30 days, and then can't be told of", async () => {
  const [young, old] = [past(29), past(31, { command: "npm test" })];
  const { fake, store, asked, move } = await ready({ words: disk([young, old]), list: gone() });
  fake.answerCall("phone_command_state", () => ({ state: "running", reason: null }));
  move(offeringList());
  await vi.waitFor(() => expect(store.runs.map(({ phase }) => phase)).toEqual(["taken", "unknown"]));
  expect(asked()).toEqual([young.id]);
});

it("one the computer had is asked about again after a question that failed", async () => {
  const { fake, store, asked } = await ready();
  fake.answerCall("phone_command_run", () => ({ state: "running", reason: null }));
  await store.start(fake.phone, ASK, false);
  let answers = 0;
  fake.answerCall("phone_command_state", () => { answers += 1; if (answers === 1) throw { message: "The connection closed.", unsure: true }; return { state: "running", reason: null }; });
  const { id } = store.runs[0];
  await store.ask(fake.phone, id);
  expect(store.runs).toMatchObject([{ phase: "taken" }]);
  await vi.waitFor(() => expect(asked()).toEqual([id, id]), { timeout: 5000 });
  expect(store.unanswered(id)).toBe(false);
});

for (const [why, list] of [
  ["its session is removed", () => ({ ...offeringList({ removed: ["rel"] }), sessions: [] })],
  ["its computer leaves the account", () => ({ ...offeringList(), machines: [], sessions: [] })],
] as const) it(`keeps only the runs whose end is not known once ${why}`, async () => {
  const runs = [past(1, { phase: "refused", why: "offer" }), past(2), past(3, { phase: "taken" }), past(4, { phase: "unknown" }), past(31, { phase: "unknown" })];
  const { fake, store, move } = await ready({ words: disk(runs), list: gone() });
  fake.answerCall("phone_command_state", () => { throw { message: "x", unsure: true }; });
  expect(store.runs).toHaveLength(5);
  expect(store.offers?.offers).toHaveLength(1);
  // Neither says that the session or the computer is gone.
  move({ ...gone({ removed: ["rel"] }), sessions: [] });
  move({ ...offeringList(), machines: [], sessions: [], relay: { state: "connecting" } });
  expect(store.runs).toHaveLength(5);
  expect(store.offers?.offers).toHaveLength(1);
  move(list());
  expect(store.runs.map(({ id }) => id)).toEqual(runs.slice(1, 4).map(({ id }) => id));
  expect(store.offers).toBeNull();
  expect(store.away("x")).toBe(false);
});

it("a run of a removed session that is known to have come to nothing goes too", async () => {
  const { fake, store, move } = await ready({ words: disk([past(2)]), list: gone() });
  fake.answerCall("phone_command_state", () => NOT_RUN("session"));
  move({ ...offeringList({ removed: ["rel"] }), sessions: [] });
  await vi.waitFor(() => { flushSync(); expect(store.runs).toEqual([]); });
});

it("is known after all once the conversation has its end", async () => {
  const { fake, store } = await ready({ words: disk([past(1, { phase: "unknown" })]) });
  store.heard(fake.phone, store.runs[0].id, "running");
  expect(store.runs).toHaveLength(1);
  store.heard(fake.phone, store.runs[0].id, "done");
  expect(store.runs).toEqual([]);
});

it("keeps which runs were put away, over a restart", async () => {
  const { store } = await ready({ words: disk([past(1, { phase: "refused" })]) });
  const { id } = store.runs[0];
  store.remove(id);
  store.remove("not a run");
  expect(store.runs).toEqual([]);
  expect(store.away(id)).toBe(true);
  expect(restoredCommands({ runs: [], offers: null, away: ["a"] }, store.box.commands).away).toEqual(["a", "x", id]);
});

it("runs the same command no second time while the first is not known", async () => {
  const { fake, store, sent } = await ready();
  let answer = (_: PhoneCommandState) => {};
  fake.answerCall("phone_command_run", () => new Promise((resolve) => { answer = resolve; }));
  const first = store.start(fake.phone, ASK, false);
  await vi.waitFor(() => expect(sent()).toHaveLength(1));
  await store.start(fake.phone, ASK, false);
  expect(store.runs).toHaveLength(1);
  // The thread saw it end before the reply came.
  store.heard(fake.phone, store.runs[0].id, "running");
  store.heard(fake.phone, store.runs[0].id, "done");
  answer({ state: "queued", reason: null });
  await first;
  expect(store.runs).toEqual([]);
  expect(sent()).toHaveLength(1);
});

it("run again, leaves the one the computer has", async () => {
  const { fake, store, sent } = await ready();
  fake.answerCall("phone_command_run", () => ({ state: "queued", reason: null }));
  await store.start(fake.phone, ASK, false);
  const [{ id }] = store.runs;
  await store.start(fake.phone, ASK, false);
  expect(sent()).toHaveLength(2);
  expect(store.runs).toHaveLength(2);
  expect(store.runs[0]).toMatchObject({ id, phase: "taken" });
  expect(store.away(id)).toBe(false);
});

it("asks why one that waited came to nothing", async () => {
  const { fake, store } = await ready();
  fake.answerCall("phone_command_run", () => ({ state: "queued", reason: null }));
  await store.start(fake.phone, ASK, false);
  fake.answerCall("phone_command_state", () => NOT_RUN("offer"));
  store.heard(fake.phone, store.runs[0].id, "failed");
  await vi.waitFor(() => expect(store.runs[0].phase).toBe("refused"));
  expect(refusal(store.runs[0], "studio")).toEqual({ text: "Not run. The conversation went on while it waited.", again: true });
});

it("only the last read of the offers counts", async () => {
  const { fake, store } = await ready();
  const answers: ((of: unknown) => void)[] = [];
  fake.answerCall("phone_command_offers", () => new Promise((resolve) => answers.push(resolve)));
  const of = (folder: string) => ({ conversation: "c", run: "r", folder, offers: [{ ...offer(CI), index: 0 }] });
  const reads = [store.read(fake.phone), store.read(fake.phone)];
  answers[1](of("/new"));
  await reads[1];
  answers[0](of("/old"));
  await Promise.all(reads);
  expect(store.look("b1", CI)).toMatchObject({ folder: "/new" });
  expect(store.look("b2", CI)).toBeNull();
  expect([...store.offered("b1")]).toEqual([CI]);
  store.stale();
  expect(store.fresh).toBe(false);
  expect(store.look("b1", CI)).not.toBeNull();
});

it("every reason has words of its own", () => {
  const reasons = ["unsaved", "away", "locked", "never", "offer", "folder", "session", "restart", "spent", "expired", "removed", "account", "withdrawn"] as const;
  const said = reasons.map((why) => refusal({ why }, "studio").text);
  expect(new Set(said).size).toBe(reasons.length);
  for (const words of said) expect(words).toMatch(/^Not run\. .+\.$/);
  expect(refusal({ why: "offer" }, "studio").again).toBe(false);
});

it("what was done while the saved words were read counts over them", () => {
  const run = (id: string, phase: Run["phase"]): Run => ({ ...ASK, id, at: 1, phase });
  expect(restoredCommands({ runs: [run("a", "going"), run("b", "going")], offers: null }, { runs: [run("b", "taken")], offers: null }).runs.map(({ id, phase }) => [id, phase]))
    .toEqual([["a", "lost"], ["b", "taken"]]);
});

it("goes with what was written as the phone leaves the account", async () => {
  const { fake, store } = await ready();
  fake.answerCall("phone_command_run", () => ({ state: "running", reason: null }));
  await store.start(fake.phone, ASK, false);
  const box = outboxOf(STUDIO, "rel");
  clearOutboxes();
  expect(box.commands).toEqual({ runs: [], offers: null });
});

it("offers what the computer has now after the page that first asked is gone", async () => {
  const { fake } = await ready();
  await fake.phone.conversationFollow(STUDIO, "other");
  let shown: string[] = [];
  const page = () => $effect.root(() => {
    const store = $derived(commandsOf(STUDIO, "other"));
    $effect(() => { shown = [...store.offered("b1")]; });
  });
  const reads = async (words: string) => {
    fake.answerCall("phone_command_offers", () => ({ conversation: "c", run: null, folder: FOLDER, offers: [offer(words)] }));
    await commandsOf(STUDIO, "other").read(fake.phone);
    flushSync();
  };
  const leave = page();
  flushSync();
  await reads("npm ci");
  expect(shown).toEqual(["npm ci"]);
  leave();
  await reads("npm test");
  stops.push(page());
  flushSync();
  expect(shown).toEqual(["npm test"]);
  await reads("npm start");
  expect(shown).toEqual(["npm start"]);
});

it("a slow answer to a run brings back nothing that was stopped meanwhile", async () => {
  let answer = (_: PhoneCommandState) => {};
  const { fake, store, sent, asked } = await ready();
  fake.answerCall("phone_command_run", () => new Promise<PhoneCommandState>((resolve) => { answer = resolve; }));
  const starting = store.start(fake.phone, ASK, false);
  await vi.waitFor(() => expect(sent()).toHaveLength(1));
  const { id } = store.runs[0];
  store.heard(fake.phone, id, "running");
  expect(store.runs).toMatchObject([{ id, phase: "taken" }]);
  store.heard(fake.phone, id, "stopped");
  answer({ state: "running", reason: null });
  await starting;
  expect(store.runs).toEqual([]);
  expect(asked()).toEqual([]);
});
