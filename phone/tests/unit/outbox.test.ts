import { afterEach, expect, test, vi } from "vitest";
import { Outbox } from "../../src/outbox.svelte";
import { AWAY, NOT_RUNNING } from "../../src/phone";
import { fakePhone } from "./fakePhone";

const boxes: Outbox[] = [];
afterEach(() => { for (const box of boxes.splice(0)) box.clear(); vi.useRealTimers(); });
function setup() {
  vi.useFakeTimers();
  const fake = fakePhone();
  fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] });
  const box = new Outbox("m", "s");
  boxes.push(box);
  return { fake, box };
}

for (const outcome of ["waiting", "history", "ended", "ended-taken", "unknown", "cut", "renumbered", "uncounted", "duplicate"] as const) {
  test(`an interrupted send checks ${outcome} before retrying its stable id`, async () => {
    const { fake, box } = setup();
    await fake.phone.conversationFollow("m", "s");
    let tries = 0;
    fake.answerCall("integrated_send", () => { if (++tries === 1) throw { message: "no answer", unsure: true }; if (outcome === "duplicate") throw { message: "message id was sent already" }; });
    fake.answerCall("integrated_snapshot", () => {
      if (outcome === "ended" || outcome === "ended-taken") throw { message: NOT_RUNNING };
      return { messages: outcome === "waiting" ? [{ message: "id", state: "queued" }] : [] };
    });
    fake.answerCall("integrated_history", () => outcome === "unknown" ? null : ({ cut: outcome === "cut", items: outcome === "renumbered" || outcome === "uncounted" ? [{ at: 1, event: { type: "message", message: "legacy-1", text: "Hello" } }] : outcome === "history" || outcome === "ended-taken" ? [{ at: 1, event: { type: "turnStarted", messages: ["id"] } }] : [] }));
    const sent = box.send(fake.phone, "id", "Hello", [], outcome === "uncounted" ? -1 : 0);
    await vi.advanceTimersByTimeAsync(0);
    expect(box.unsent[0].state).toBe("waiting");
    expect(tries).toBe(1);
    await vi.advanceTimersByTimeAsync(2000);
    await sent;
    expect(tries).toBe(outcome === "ended" || outcome === "duplicate" ? 2 : 1);
    expect(box.unsent[0].state).toBe(outcome === "unknown" || outcome === "cut" || outcome === "uncounted" ? "dropped" : "held");
    expect(fake.calls.filter((call) => call.method === "integrated_send").every((call) => call.params.message === "id")).toBe(true);
  });
}

test("away messages wait without polling and deliver in order when following returns", async () => {
  const { fake, box } = setup();
  let up = false;
  fake.answerCall("integrated_send", () => { if (!up) throw { message: AWAY }; });
  const first = box.send(fake.phone, "one", "First", [], 0);
  const second = box.send(fake.phone, "two", "Second", [], 0);
  await vi.advanceTimersByTimeAsync(0);
  fake.setSessions({ inAccount: true, relay: { state: "connecting" }, sessions: [], machines: [] });
  await vi.advanceTimersByTimeAsync(600_000);
  expect(fake.calls).toHaveLength(1);
  up = true;
  fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] });
  await vi.advanceTimersByTimeAsync(2000);
  await Promise.all([first, second]);
  expect(fake.calls.map((call) => call.params.message)).toEqual(["one", "one", "two"]);
});
