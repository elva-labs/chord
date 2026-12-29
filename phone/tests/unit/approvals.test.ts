import { approvalsOf } from "../../src/approvals.svelte";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { resetSessions, take } from "../../src/sessions.svelte";
import { detail, REV, run, teamList, TEST, waitingRun, waits } from "../approvals";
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
  store.keep(REV, "Fixed since", "seen-4");
  fake.answerCall("phone_approvals_waive", () => { throw { message: "That approval or the work has changed. Read the run again.", refused: true }; });
  expect(await waive("Fixed since")).toBe(false);
  expect(store.problems[REV]).toBe("The work changed after you opened this, so nothing was waived. This is how it stands now.");
  expect(store.draft(REV)).toEqual({ reason: "Fixed since", seen: "seen-4" });
  expect(store.again).toBe(1);
  store.forgive(REV);
  expect(store.problems[REV]).toBeUndefined();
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
  store.keep(REV, "Fixed since", "seen-4");
  fake.answerCall("phone_approvals_waive", () => { throw { message: "The connection closed.", unsure: true }; });
  await waive("Fixed since");
  await read();
  expect(store.problems[REV]).toBe("This still waits for you on studio. Answer it again.");
  expect(store.draft(REV)?.reason).toBe("Fixed since");
});

it("takes an answer done under the lock as done", async () => {
  const { fake, store, of, waive } = await team();
  store.keep(REV, " Fixed since ", "seen-4");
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

it("keeps the line for the lead until it is sent", async () => {
  const { fake, store, allow } = await team();
  fake.answerCall("phone_approvals_allow_round", () => ({ allowed: true, told: false, lead: "lead", message: "m1", text: "I allowed Reviewer another round on the change." }));
  await allow();
  expect(store.untold).toEqual({ message: "m1", text: "I allowed Reviewer another round on the change." });
  store.tidy(undefined);
  expect(store.untold).not.toBeNull();
  store.told();
  expect(store.untold).toBeNull();
});

it("keeps each approval's reason apart, saved, until the run lets go of it", async () => {
  const both = waitingRun({ waiting: [waits(TEST, "Tester"), waits()], approvals: run().approvals });
  const { store } = await team(both);
  store.keep(REV, "One", "seen-4");
  store.keep(TEST, "Two", "seen-3");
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
