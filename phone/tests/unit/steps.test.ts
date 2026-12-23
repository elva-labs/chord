// The agent's list of steps through what a phone goes through.
import { afterEach, describe, expect, test } from "vitest";
import type { IntegratedEventBody, IntegratedHistory, IntegratedSnapshot } from "../../src/core";
import { currentSteps } from "$lib/steps.svelte";
import { clearOutboxes } from "../../src/outbox.svelte";
import { Talk } from "../../src/talk.svelte";
import { relaySnapshot } from "../conversations";
import { fakePhone } from "./fakePhone";

type Items = IntegratedHistory["items"];
const said = (message: string): IntegratedEventBody => ({ type: "message", message, state: "sent", error: null, text: message, images: [] });
const text = (block: string): IntegratedEventBody => ({ type: "text", block, parent: null, text: block, done: true });
const list = (done: number, n = 4): IntegratedEventBody => ({
  type: "plan", call: null, parent: null, text: null,
  steps: Array.from({ length: n }, (_, at) => ({ text: `Step ${at + 1}`, status: at < done ? "done" : at === done ? "active" : "pending" })),
});
const ended = (outcome: "done" | "interrupted" = "done"): IntegratedEventBody =>
  ({ type: "turnEnded", outcome, error: null, totalCostUsd: null, durationMs: null, usage: null });
const items = (...events: IntegratedEventBody[]): Items => events.map((event, at) => ({ at: at + 1, event }));
const started: IntegratedEventBody = { type: "turnStarted", messages: ["m1"] };

const talks: Talk[] = [];
afterEach(() => { talks.splice(0).forEach((talk) => talk.close()); clearOutboxes(); });

/** A followed conversation; `reads` is what the computer's records hold. */
async function open(first: Items) {
  const fake = fakePhone();
  const host = { reads: first, snapshot: relaySnapshot() as IntegratedSnapshot };
  fake.answerCall("integrated_history", () => ({ items: host.reads, cut: false }));
  fake.answerCall("integrated_snapshot", () => host.snapshot);
  const talk = new Talk(fake.phone, "m", "s");
  talks.push(talk);
  await talk.open();
  const tell = (event: IntegratedEventBody) => fake.tellItem({ machine: "m", token: "s", event: { ...event, id: "run-2" } });
  return { talk, host, tell, steps: () => currentSteps(talk.conversation) };
}
const parts = (talk: Talk) => talk.conversation.entries.flatMap((entry) =>
  entry.kind === "agent" ? entry.parts.map((part) => ("block" in part ? part.block : part.kind)) : []);

describe("a conversation read again", () => {
  test("keeps its list known as the same one, further on", async () => {
    const { talk, host, steps } = await open(items(said("m1"), started, text("a"), list(1), text("b")));
    const { listKey } = steps()!.plan;
    host.reads = items(said("m1"), started, text("a"), list(1), text("b"), list(2));
    await talk.retry();
    expect(steps()).toMatchObject({ count: "3 of 4", plan: { listKey } });
  });

  test("keeps a list its agent's records lack, where it stood, and goes on from there", async () => {
    const { talk, tell, steps } = await open(items(said("m1"), started, text("a"), text("b")));
    tell(list(1));
    tell(text("c"));
    const { listKey } = steps()!.plan;
    await talk.retry();
    expect(steps()).toMatchObject({ count: "2 of 4", plan: { listKey } });
    expect(parts(talk)).toEqual(["a", "b", "plan"]);
    tell(list(2));
    expect(steps()).toMatchObject({ count: "3 of 4", plan: { listKey } });
    expect(parts(talk).filter((part) => part === "plan")).toHaveLength(1);
  });

  test("lets a list go that may have moved on unheard before the turn ended", async () => {
    const { talk, host, tell, steps } = await open(items(said("m1"), started, text("a")));
    tell(list(1));
    host.reads = items(said("m1"), started, text("a"), text("b"), ended());
    host.snapshot = relaySnapshot(false);
    await talk.retry();
    expect(steps()).toBeNull();
  });

  test("keeps a stopped list its records lack", async () => {
    const { talk, host, tell, steps } = await open(items(said("m1"), started, text("a")));
    tell(list(1));
    tell(ended("interrupted"));
    host.reads = items(said("m1"), started, text("a"), ended("interrupted"));
    host.snapshot = relaySnapshot(false);
    await talk.retry();
    expect(steps()).toMatchObject({ prefix: "Stopped at 2 of 4", still: true });
  });

  test("lets the list go where the user wrote since", async () => {
    const { talk, host, tell, steps } = await open(items(said("m1"), started, text("a")));
    tell(list(1));
    host.reads = items(said("m1"), started, text("a"), ended(), said("m2"), { type: "turnStarted", messages: ["m2"] }, text("b"));
    await talk.retry();
    expect(steps()).toBeNull();
  });
});

test("a computer that tells no steps leaves nothing to show", async () => {
  const { talk, steps } = await open(items(said("m1"), started, text("a")));
  await talk.retry();
  expect(steps()).toBeNull();
});

/** The list as a computer tells it beside what it reads. */
const told = (done: number, messages = ["m1"], at = 50) => {
  const { steps } = list(done) as Extract<IntegratedEventBody, { type: "plan" }>;
  return { messages, at, steps };
};
const planned = (talk: Talk) => parts(talk).filter((part) => part === "plan");

describe("a list told beside a conversation that does not hold it", () => {
  /** A followed conversation whose first read goes with `plan`. */
  async function tellsWith(first: Items, plan: ReturnType<typeof told> | undefined, working = true) {
    const fake = fakePhone();
    const host = { reads: first, snapshot: { ...relaySnapshot(working), plan } as IntegratedSnapshot };
    fake.answerCall("integrated_history", () => ({ items: host.reads, cut: false }));
    fake.answerCall("integrated_snapshot", () => host.snapshot);
    const talk = new Talk(fake.phone, "m", "s");
    talks.push(talk);
    await talk.open();
    return { talk, host, tell: (event: IntegratedEventBody) => fake.tellItem({ machine: "m", token: "s", event: { ...event, id: "run-2" } }), steps: () => currentSteps(talk.conversation) };
  }

  test("shows at once, goes on with the next update and stays one list", async () => {
    const { talk, host, tell, steps } = await tellsWith(items(said("m1"), started, text("a")), told(1));
    expect(steps()).toMatchObject({ count: "2 of 4", label: "Step 2" });
    const { listKey } = steps()!.plan;
    host.snapshot = { ...host.snapshot, plan: told(2) };
    await talk.retry();
    expect(steps()).toMatchObject({ count: "3 of 4", plan: { listKey } });
    tell(list(3));
    expect(steps()).toMatchObject({ count: "4 of 4", plan: { listKey } });
    expect(planned(talk)).toHaveLength(1);
  });

  test("says how far a turn that ended came", async () => {
    const { steps } = await tellsWith(items(said("m1"), started, text("a"), ended()), told(1), false);
    expect(steps()).toMatchObject({ label: "Ended with 3 of 4 steps left" });
  });

  test("gives way to the list the read holds", async () => {
    const { talk, steps } = await tellsWith(items(said("m1"), started, list(2)), told(1));
    expect(steps()).toMatchObject({ count: "3 of 4" });
    expect(planned(talk)).toHaveLength(1);
  });

  test("is not of work on a later message", async () => {
    const { steps } = await tellsWith(items(said("m1"), started, text("a"), ended(), said("m2"), { type: "turnStarted", messages: ["m2"] }, text("b")), told(1));
    expect(steps()).toBeNull();
  });

  test("goes by the time where the record names messages its own way", async () => {
    const read = items(said("x1"), { type: "turnStarted", messages: ["x1"] }, text("a"));
    expect((await tellsWith(read, told(1))).steps()).toMatchObject({ count: "2 of 4" });
    expect((await tellsWith(read, told(1, ["m1"], 0))).steps()).toBeNull();
  });

  for (const over of [false, true]) test(`comes with a part read from the middle of a turn, and is there once with the part before it, ${over ? "ended" : "running"}`, async () => {
    const all = items(said("m1"), started, text("a"), list(1), text("b"), text("c"), ...(over ? [ended()] : []));
    const fake = fakePhone();
    fake.answerCall("integrated_history", (params) => {
      const before = (params as { part?: { before?: string } }).part?.before !== undefined;
      const [from, to] = before ? [0, 4] : [4, all.length];
      return { items: all.slice(from, to), cut: !before, ...(before ? {} : { plan: told(1) }),
        part: { ids: all.slice(from, to).map((_, at) => `i${from + at}`), before: !before, after: before, missing: false, shortened: false } };
    });
    fake.answerCall("integrated_snapshot", () => relaySnapshot(!over));
    const talk = new Talk(fake.phone, "m", "s");
    talks.push(talk);
    await talk.open();
    const steps = () => currentSteps(talk.conversation);
    const shown = steps()!.label;
    expect(shown).toBe(over ? "Ended with 3 of 4 steps left" : "Step 2");
    await talk.earlier();
    expect(parts(talk)).toContain("a");
    expect(steps()).toMatchObject({ label: shown });
    expect(planned(talk)).toHaveLength(1);
  });
});
