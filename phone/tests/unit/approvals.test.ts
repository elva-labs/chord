import { approvalsOf, type Approvals } from "../../src/approvals.svelte";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { resetSessions, take } from "../../src/sessions.svelte";
import { approval, detail, REV, run, teamList, TEST, waitingRun, waits } from "../approvals";
import { STUDIO } from "../lists";
import { fakePhone } from "./fakePhone";

afterEach(() => { clearOutboxes(); resetSessions(); vi.useRealTimers(); });

async function team(of = waitingRun()) {
  const fake = fakePhone();
  const list = teamList(of);
  fake.setSessions(list);
  take(list);
  await fake.phone.conversationFollow(STUDIO, "lead");
  fake.answerCall("phone_approvals", () => detail(of));
  const store = approvalsOf(STUDIO, "lead");
  await store.read(fake.phone, "lead", "studio");
  const move = (next: typeof of) => { fake.setSessions(teamList(next)); take(teamList(next)); fake.answerCall("phone_approvals", () => detail(next)); };
  const read = () => store.read(fake.phone, "lead", "studio");
  const allow = () => store.decide(fake.phone, "lead", { gate: REV, seen: "seen-4", reason: null }, "studio");
  const waive = (reason: string) => store.decide(fake.phone, "lead", { gate: REV, seen: "seen-4", reason }, "studio");
  const sent = () => fake.calls.filter(({ method }) => method !== "phone_approvals").map(({ method, params }) => [method, params]);
  return { fake, store, of, move, read, allow, waive, sent };
}

/** Types a reason for a waiver of the work marked `seen-` and the id. */
function write(store: Approvals, gate: number, reason: string) {
  store.begin(gate, `seen-${gate}`);
  store.type(gate, reason);
}

it("names what was shown, once, and hides the approval until the list moves", async () => {
  const { fake, store, of, allow, sent } = await team();
  let done = (_: unknown) => {};
  fake.answerCall("phone_approvals_allow_round", () => new Promise((resolve) => (done = resolve)));
  const first = allow();
  expect(await allow()).toBe(false);
  done({ allowed: true, told: true });
  expect(await first).toBe(true);
  expect(sent()).toEqual([["phone_approvals_allow_round", { gate: REV, seen: "seen-4" }]]);
  expect(store.waiting(of)).toEqual([]);
  expect(store.waiting(waitingRun({ revision: "w2" }))).toHaveLength(1);
});

it("says why it was refused in its own words, and keeps the reason", async () => {
  const { fake, store, waive } = await team();
  write(store, REV, "Fixed since");
  fake.answerCall("phone_approvals_waive", () => { throw { message: "That approval or the work has changed. Read the run again.", refused: true }; });
  expect(await waive("Fixed since")).toBe(false);
  expect(store.problems[REV]).toBe("The work changed after you opened this, so nothing was waived. This is how it stands now.");
  expect(store.draft(REV)).toEqual({ reason: "Fixed since", seen: "seen-4" });
  expect(store.again).toBe(1);
  expect(store.moved).toBe(REV);
  store.forgive(REV);
  expect(store.problems[REV]).toBeUndefined();
  expect(store.moved).toBeNull();
});

it("moves the mark of a waiver only as one is begun", async () => {
  const { fake, store, of, read, waive } = await team();
  store.type(REV, "Of nothing");
  expect(store.draft(REV)).toBeNull();
  write(store, REV, "Fixed since");
  fake.answerCall("phone_approvals", () => detail(of, { [REV]: { seen: "newer" } }));
  await read();
  store.type(REV, "Fixed since then");
  fake.answerCall("phone_approvals_waive", () => { throw { message: "That approval or the work has changed. Read the run again.", refused: true }; });
  await waive("Fixed since then");
  expect(store.behind).toBe(true);
  await read();
  expect(store.behind).toBe(false);
  expect(store.draft(REV)).toEqual({ reason: "Fixed since then", seen: "seen-4" });
  store.begin(REV, "newer");
  expect(store.draft(REV)).toEqual({ reason: "Fixed since then", seen: "newer" });
});

it("says that the work moved while the reply was lost", async () => {
  const { fake, store, of, read, waive } = await team();
  write(store, REV, "Fixed since");
  fake.answerCall("phone_approvals_waive", () => { throw { message: "The connection closed.", unsure: true }; });
  await waive("Fixed since");
  expect(store.moved).toBeNull();
  fake.answerCall("phone_approvals", () => detail(of, { [REV]: { seen: "newer" } }));
  await read();
  expect(store.problems[REV]).toBe("The work has changed, and this still waits for you on studio. This is how it stands now.");
  expect(store.moved).toBe(REV);
  expect(store.draft(REV)?.seen).toBe("seen-4");
});

it("reads again after a lost reply and sends nothing again", async () => {
  const { fake, store, of, move, read, allow, sent } = await team();
  fake.answerCall("phone_approvals_allow_round", () => { throw { message: "The connection closed.", unsure: true }; });
  expect(await allow()).toBe(false);
  expect(store.problems[REV]).toContain("No word from studio yet");
  expect(store.problems[REV]).not.toMatch(/nothing/i);
  // No other answer goes while that is not known.
  expect(await allow()).toBe(false);
  fake.answerCall("phone_approvals", () => { throw { message: "The machine is not reachable." }; });
  await read();
  expect(store.lost).not.toBeNull();
  move({ ...of, waiting: [], revision: "w2" });
  await read();
  expect(store.lost).toBeNull();
  expect(store.problems[REV]).toBeUndefined();
  expect(sent()).toHaveLength(1);
});

it("asks for a new press where the lost answer never got there", async () => {
  const { fake, store, read, waive } = await team();
  write(store, REV, "Fixed since");
  fake.answerCall("phone_approvals_waive", () => { throw { message: "The connection closed.", unsure: true }; });
  await waive("Fixed since");
  await read();
  expect(store.problems[REV]).toBe("This still waits for you on studio. Answer it again.");
  expect(store.draft(REV)?.reason).toBe("Fixed since");
});

it("takes an answer done under the lock as done", async () => {
  const { fake, store, of, waive } = await team();
  write(store, REV, " Fixed since ");
  fake.answerCall("phone_approvals_waive", () => { throw { completed: true }; });
  expect(await waive(" Fixed since ")).toBe(true);
  expect(store.draft(REV)).toBeNull();
  expect(store.waiting(of)).toEqual([]);
});

it("does not lay a read that began before the answer", async () => {
  const { fake, store, of, read, allow } = await team();
  let answer = (_: unknown) => {};
  fake.answerCall("phone_approvals", () => new Promise((resolve) => (answer = resolve)));
  const old = read();
  const before = store.detail;
  fake.answerCall("phone_approvals_allow_round", () => ({ allowed: true, told: true }));
  await allow();
  answer(detail(of, { [REV]: { asks: 9 } }));
  await old;
  expect(store.detail).toBe(before);
});

it("keeps the line for the lead until it is sent, or of no more use", async () => {
  const { fake, store, of, allow } = await team();
  fake.answerCall("phone_approvals_allow_round", () => ({ allowed: true, told: false, lead: "lead", message: "m1", text: "I allowed Reviewer another round on the change." }));
  await allow();
  const told = { message: "m1", text: "I allowed Reviewer another round on the change." };
  const kept = outboxOf(STUDIO, "lead").approvals;
  const reads = run({ approvals: of.approvals });
  for (const still of [of, reads]) {
    store.tidy(still);
    expect(store.untold(still)).toEqual(told);
  }
  // A run the list leaves out for a moment takes nothing with it.
  store.tidy(undefined);
  expect(store.untold(reads)).toEqual(told);
  const over = [
    run({ approvals: [approval(REV, "Reviewer", "change", "approved")] }),
    waitingRun({ waiting: [waits(REV, "Reviewer", { asks: 4, allowed: 1 })] }),
    run({ approvals: [approval(91, "Designer", "plan", "waiting")] }),
  ];
  for (const next of over) {
    outboxOf(STUDIO, "lead").approvals = kept;
    expect(store.untold(next)).toBeNull();
    store.tidy(next);
    expect(store.untold(reads)).toBeNull();
  }
  outboxOf(STUDIO, "lead").approvals = kept;
  store.told();
  expect(store.untold(reads)).toBeNull();
});

it("keeps each approval's reason apart, saved, until the run lets go of it", async () => {
  const both = waitingRun({ waiting: [waits(TEST, "Tester"), waits()], approvals: run().approvals });
  const { store } = await team(both);
  write(store, REV, "One");
  write(store, TEST, "Two");
  const saved = outboxOf(STUDIO, "lead").saved();
  clearOutboxes();
  expect(approvalsOf(STUDIO, "lead").draft(REV)).toBeNull();
  outboxOf(STUDIO, "lead").restore(fakePhone().phone, saved);
  const again = approvalsOf(STUDIO, "lead");
  again.tidy(waitingRun());
  expect(again.draft(REV)?.reason).toBe("One");
  expect(again.draft(TEST)).toBeNull();
  again.tidy(undefined);
  expect(again.draft(REV)).toBeNull();
});
