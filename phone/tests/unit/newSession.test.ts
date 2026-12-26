import { expect, test, vi } from "vitest";
import { clearOutboxes, followOutgoing, saveStart, outgoing } from "../../src/outbox.svelte";
import { draft as starts, NewSession, unavailable } from "../../src/newSession.svelte";
import { fakePhone } from "./fakePhone";
import { LAB, machine, session, STUDIO } from "../lists";

test("the chip wins, then recent projects and their last available agent", async () => {
  const draft = new NewSession();
  const fake = fakePhone();
  const machines = [machine(STUDIO, "Studio", { phoneStart: true }), machine(LAB, "Lab")];
  const sessions = [session("a", "One", { project: "/one", harness: "codex" })];
  const list = { machines, sessions, inAccount: true, relay: { state: "connected" as const } };
  draft.open(list, LAB);
  expect(draft.machine).toBe(LAB);
  expect(unavailable(machines[1])).toContain("Update");
  draft.open(list, null);
  expect(draft.machine).toBe(STUDIO);
  fake.answerCall("phone_projects", () => [
    { value: "/empty", agents: [] },
    { value: "/one", agents: [{ value: "other" }, { value: "codex" }] },
  ]);
  await draft.load(fake.phone, sessions, null);
  expect(draft.projects.map(p => p.value)).toEqual(["/one", "/empty"]);
  expect(draft.agent).toBe("codex");
  draft.text = "Hello";
  fake.answerCall("phone_start", () => { throw { message: "Lost reply", unsure: true }; });
  await draft.start(fake.phone, async () => {});
  expect(draft.error).toBe("Lost reply");
  expect(draft.text).toBe("Hello");
  await draft.load(fake.phone, [], "Away");
  await draft.load(fake.phone, [], null);
  expect(draft.project).toBe("/one");
  expect(draft.agent).toBe("codex");
  fake.answerCall("phone_start", () => ({ token: "new" }));
  const result = await draft.start(fake.phone, async () => {});
  expect(result?.token).toBe("new");
  expect(fake.calls[1].params).toEqual(fake.calls[3].params);
  expect(fake.calls[3].params).toEqual({ project: "/one", agent: "codex", text: "Hello", id: expect.any(String) });
  expect(draft.text).toBe("");
});

test("the sealed draft survives a lost reply and a fresh phone app", async () => {
  clearOutboxes();
  let sealed: string | null = null;
  const fake = fakePhone();
  fake.phone.outgoing = async words => {
    if (words !== undefined) sealed = words;
    return sealed;
  };
  let stop = followOutgoing(fake.phone);
  try {
    await vi.waitFor(() => expect(outgoing.ready).toBe(true));
    Object.assign(starts.current, { projects: [{ value: "/one", agents: [{ value: "codex" }] }], machine: STUDIO, project: "/one", agent: "codex", text: "Check this" });
    let before = "";
    fake.answerCall("phone_start", () => {
      before = sealed ?? "";
      throw { unsure: true, message: "Lost reply" };
    });
    await starts.current.start(fake.phone, saveStart);
    const sent = fake.calls[0].params;
    expect(JSON.parse(before).start.attempt.id).toBe(sent.id);
    stop();
    clearOutboxes();
    expect(starts.current.text).toBe("");
    stop = followOutgoing(fake.phone);
    await vi.waitFor(() => expect(outgoing.ready).toBe(true));
    expect(starts.current.text).toBe("Check this");
    starts.current.open({ machines: [machine(STUDIO, "Studio")], sessions: [], inAccount: true, relay: { state: "connected" } }, null);
    fake.answerCall("phone_projects", () => [{ value: "/one", agents: [{ value: "codex" }] }]);
    await starts.current.load(fake.phone, [], null);
    fake.answerCall("phone_start", () => ({ token: "same" }));
    await starts.current.start(fake.phone, saveStart);
    expect(fake.calls.at(-1)?.params).toEqual(sent);
    expect(JSON.parse(sealed ?? "{}").start).toBeUndefined();
  } finally {
    stop();
    clearOutboxes();
  }
});

test("a failed save prevents launching an unrecorded attempt", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  Object.assign(form, { projects: [{ value: "/one", agents: [{ value: "codex" }] }], machine: STUDIO, project: "/one", agent: "codex", text: "Hello" });
  await form.start(fake.phone, async () => { throw new Error("full"); });
  expect(form.text).toBe("Hello");
  expect(form.error).toContain("Nothing was sent");
  expect(fake.calls).toEqual([]);
});

test("an unsent draft keeps its destination and waits for a missing choice", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  Object.assign(form, { machine: LAB, project: "/two", agent: "other", text: "Check here" });
  const restored = new NewSession();
  restored.restore(JSON.parse(JSON.stringify(form.saved())));
  restored.open({ machines: [machine(STUDIO, "Studio")], sessions: [], inAccount: true, relay: { state: "connected" } }, STUDIO);
  expect(restored.machine).toBe(LAB);
  fake.answerCall("phone_projects", () => [{ value: "/one", agents: [{ value: "codex" }] }]);
  await restored.load(fake.phone, [], null);
  expect(restored.selected).toBeUndefined();
  expect(restored.canStart).toBe(false);
  fake.answerCall("phone_projects", () => [{ value: "/two", agents: [{ value: "codex" }] }]);
  await restored.load(fake.phone, [], null);
  expect(restored.selected?.value).toBe("/two");
  expect(restored.canStart).toBe(false);
  expect(restored.saved()).toEqual(form.saved());
  await restored.start(fake.phone, async () => {});
  expect(fake.calls.every(call => call.method === "phone_projects")).toBe(true);
});
