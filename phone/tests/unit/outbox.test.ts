import { afterEach, expect, test, vi } from "vitest";
import { flushSync } from "svelte";
import { Outbox, clearOutboxes, outboxOf, followOutgoing, savedOutboxes } from "../../src/outbox.svelte";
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
    expect(box.unsent[0]?.state).toBe(outcome === "unknown" || outcome === "cut" || outcome === "uncounted" ? "dropped" : ["history", "ended-taken", "renumbered"].includes(outcome) ? undefined : "held");
    expect(fake.calls.filter((call) => call.method === "integrated_send").every((call) => call.params.message === "id")).toBe(true);
  });
}

test("away messages wait without polling and deliver in order when following returns", async () => {
  const { fake, box } = setup();
  await fake.phone.conversationFollow("m", "s");
  let up = false;
  fake.answerCall("integrated_send", () => { if (!up) throw { message: AWAY }; });
  const first = box.send(fake.phone, "one", "> Publish\nFirst", [], 0, undefined, "First");
  const second = box.send(fake.phone, "two", "Second", [], 0, undefined, "Second");
  await vi.advanceTimersByTimeAsync(0);
  fake.setSessions({ inAccount: true, relay: { state: "connecting" }, sessions: [], machines: [] });
  await vi.advanceTimersByTimeAsync(600_000);
  expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(1);
  up = true;
  fake.setSessions({ inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] });
  await vi.advanceTimersByTimeAsync(2000);
  await Promise.all([first, second]);
  expect(fake.calls.filter((call) => call.method === "integrated_send").map((call) => call.params.message)).toEqual(["one", "one", "two"]);
  expect(fake.calls.filter((call) => call.method === "integrated_send").map((call) => call.params.userRequest)).toEqual(["First", "First", "Second"]);
});

test("durable words keep text, bound images and exclude every request answer", async () => {
  const { box, fake } = setup();
  box.text = "Keep all of this text";
  box.images = [{ data: "x".repeat(3 * 1024 * 1024), mediaType: "image/png" } as never];
  box.keepAsk("secret", { own: ["never keep this"], secret: [true], deny: "nor this answer" });
  const saved = box.saved();
  expect(saved.text).toBe("Keep all of this text");
  expect(saved.images).toEqual(box.images);
  expect(saved.missingImages).toBe(false);
  expect(JSON.stringify(saved)).not.toContain("answer");
  const restored = new Outbox("m", "s");
  boxes.push(restored);
  restored.restore(fake.phone, saved);
  expect(restored.text).toBe(saved.text);
  expect(restored.attachments.needsChoice).toBe(false);
  expect(restored.images).toEqual(box.images);
  expect(restored.saved().missingImages).toBe(false);
});

test("an image-only draft remains reachable while choosing and clears its saved flag on cancel", () => {
  const { box } = setup();
  box.attachments.openPicker();
  expect(box.pending).toBe(true);
  expect(box.saved().missingImages).toBe(true);
  document.querySelector('[data-testid="attach-input"]')!.dispatchEvent(new Event("cancel"));
  expect(box.pending).toBe(false);
  expect(box.saved().missingImages).toBe(false);
});

test("drafts restore from the sealed bridge after a debounce and a fresh realm", async () => {
  vi.useFakeTimers();
  clearOutboxes();
  const fake = fakePhone();
  let sealed: string | null = null;
  fake.phone.outgoing = vi.fn(async (words?: string) => {
    if (words !== undefined) { sealed = words; return null; }
    return sealed;
  });
  const stop = followOutgoing(fake.phone);
  await vi.advanceTimersByTimeAsync(0);
  outboxOf("m", "s").text = "Words before Android ended the app";
  flushSync();
  await vi.advanceTimersByTimeAsync(299);
  expect(sealed).toBeNull();
  await vi.advanceTimersByTimeAsync(1);
  expect(sealed).toContain("Words before Android");
  stop();
  await vi.advanceTimersByTimeAsync(0);
  clearOutboxes();
  const again = followOutgoing(fake.phone);
  await vi.advanceTimersByTimeAsync(0);
  expect(outboxOf("m", "s").text).toBe("Words before Android ended the app");
  again();
  await vi.advanceTimersByTimeAsync(0);
  clearOutboxes();
});

test("saved drafts retain words and images", () => {
  clearOutboxes();
  const first = outboxOf("a", "one");
  const second = outboxOf("b", "two");
  first.text = "First words";
  second.text = "Second words";
  const image = { data: "x".repeat(1024), mediaType: "image/png" } as never;
  first.images = [image];
  second.images = [image];
  const saved = JSON.parse(savedOutboxes());
  expect(saved.boxes.map((box: { text: string }) => box.text)).toEqual(["First words", "Second words"]);
  expect(saved.boxes.map((box: { images: unknown[] }) => box.images.length)).toEqual([1, 1]);
  expect(saved.boxes[1].missingImages).toBe(false);
  clearOutboxes();
});

test("a held message restored after its run ended is found in history without another send", async () => {
  const { fake, box } = setup();
  await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => null);
  await box.send(fake.phone, "stable-id", "Already taken", [], 0);
  const saved = box.saved();
  box.clear();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  fake.answerCall("integrated_history", () => ({ cut: false, items: [{ at: 1, event: { type: "turnStarted", messages: ["stable-id"] } }] }));
  const restored = new Outbox("m", "s");
  boxes.push(restored);
  restored.restore(fake.phone, saved);
  await vi.advanceTimersByTimeAsync(0);
  expect(restored.unsent).toEqual([]);
  expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(1);
});
