import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/svelte";
import { currentSteps } from "$lib/steps.svelte";
import Parts from "$lib/components/conversation/Parts.svelte";
import { Conversation, waitsForTurn, type Entry, type ToolCall } from "$lib/conversation.svelte";
import type { IntegratedEventBody } from "$lib/core";
import { segments } from "$lib/thread";
import { fakeIntegrated, type FakeIntegratedOptions } from "../fakeIntegrated";
import { carriedBy, carries, typedWords, unansweredNote } from "$lib/instructions";

const M1 = "11111111-1111-4111-8111-111111111111";
const M2 = "22222222-2222-4222-8222-222222222222";
const M3 = "33333333-3333-4333-8333-333333333333";

it("a command that came to nothing can be put away from the thread, and one that ran can't", () => {
  const conversation = new Conversation();
  const told = { text: "npm test", exitCode: null, output: null, truncated: false, error: null };
  for (const [command, state] of [["c1", "dropped"], ["c2", "done"], ["c3", "failed"]] as const) conversation.apply({ type: "command", command, state, ...told });
  conversation.forget("c1");
  expect(Object.keys(conversation.commands)).toEqual(["c1", "c2", "c3"]);
  for (const id of ["c1", "c2", "c3"]) conversation.forget(id, true);
  expect(Object.keys(conversation.commands)).toEqual(["c2"]);
  expect(conversation.entries.map((entry) => entry.kind === "command" && entry.command)).toEqual(["c2"]);
});

it("retrying a dropped picture removes its old entry without removing a taken message", () => {
  const conversation = new Conversation();
  for (const [message, state] of [[M1, "taken"], [M2, "dropped"]] as const) {
    conversation.apply({ type: "message", message, text: "", images: [{ mediaType: "image/png", data: "AAAA" }], state, error: null });
  }
  conversation.forget(M2);
  expect(conversation.messages[M2]).toBeDefined();
  conversation.forget(M2, true);
  conversation.forget(M1, true);
  expect(conversation.order).toEqual([M1]);
  expect(Object.keys(conversation.messages)).toEqual([M1]);
  expect(outline(conversation.entries)).toEqual([`you:${M1}`]);
});

/** A scripted session whose every event goes to a conversation, as the
    window plays them, with a clock the test moves. */
function played(options: FakeIntegratedOptions = {}, agent: "claude-code" | "codex" = "claude-code") {
  const fake = fakeIntegrated(options);
  let now = 1_000;
  const conversation = new Conversation(() => now);
  let id = "";
  fake.subscribe((event) => {
    if (event.id !== id && id !== "") return;
    const { id: _id, ...body } = event;
    conversation.apply(body as Parameters<Conversation["apply"]>[0]);
  });
  // The ready that goes out before the start answers is the session's.
  id = "int-1";
  fake.start({ agent, project: "/repo", model: agent === "codex" ? undefined : "sonnet" });
  const tick = (ms = 1000) => (now += ms);
  const send = (message: string, text: string) => {
    conversation.sending(message, text);
    fake.send(id, message, text);
  };
  const run = (command: string, text: string) => {
    conversation.running(command, text);
    fake.run(id, command, text);
  };
  return { fake, conversation, id, tick, send, run };
}

/** The thread as kinds and what each holds, for an assertion to read. */
function outline(entries: Entry[]): string[] {
  return entries.map((entry) => {
    if (entry.kind === "user") return `you:${entry.message}`;
    if (entry.kind === "command") return `command:${entry.command}`;
    if (entry.kind === "agent")
      return `agent:${entry.turn}:${entry.parts.map((part) => part.kind).join(",")}`;
    if (entry.kind === "note") return `note:${entry.tone}:${entry.text}`;
    if (entry.kind === "rewound") return `rewound${entry.undo ? ":undo" : ""}`;
    if (entry.kind === "team") return `team:${entry.text}`;
    if (entry.kind === "reread") return `reread:${entry.text}`;
    if (entry.kind === "forgot") return `forgot:${entry.name}`;
    if (entry.kind === "review") return `review:${entry.turn}:${entry.target}${entry.review === null ? "" : ":done"}`;
    return `compaction:${entry.done ? "done" : "running"}`;
  });
}

const agentParts = (conversation: Conversation, at = -1) => {
  const entries = conversation.entries.filter((entry) => entry.kind === "agent");
  const entry = entries.at(at);
  if (entry?.kind !== "agent") throw new Error("no run there");
  return entry.parts;
};

describe("a conversation, from the core's events", () => {
  it("keeps a goal command and what the agent said of the goal out of the thread", () => {
    const conversation = new Conversation(() => 1_000);
    const apply = (event: Parameters<Conversation["apply"]>[0]) => conversation.apply(event);
    apply({ type: "message", message: M1, state: "sent", error: null, text: "/goal ship it", images: [], goal: true });
    apply({ type: "turnStarted", messages: [M1] });
    apply({ type: "goal", said: { kind: "set", objective: "ship it" } });
    apply({ type: "message", message: M1, state: "taken", error: null, text: "/goal ship it", images: [], goal: true });
    apply({ type: "text", block: "b1", parent: null, text: "On it", done: true });
    apply({ type: "goal", said: { kind: "notMet", objective: "ship it", reason: "not yet" } });
    apply({ type: "message", message: M2, state: "sent", error: null, text: "also lint", images: [] });
    expect(conversation.messages[M1].goal).toBe(true);
    const drawn = outline(conversation.entries);
    expect(drawn).not.toContain(`you:${M1}`);
    expect(drawn.some((line) => line.startsWith("agent:"))).toBe(true);
  });

  it("knows the session from ready: its id, settings and what it offers", () => {
    const { conversation } = played();
    expect(conversation.sessionId).toBe("integrated-session-1");
    expect(conversation.settings).toEqual({ model: "sonnet", mode: "default", effort: null });
    expect(conversation.efforts).toEqual(["low", "medium", "high"]);
    expect(conversation.ready?.models.map((model) => model.value)).toEqual(["default", "haiku", "sonnet"]);
    expect(conversation.ready?.modes.map((mode) => mode.value)).toContain("plan");
    expect(conversation.state).toBe("idle");
    expect(conversation.entries).toEqual([]);
  });

  it("knows whether the session reads only, from its events and from a snapshot", () => {
    const { fake, conversation, id } = played();
    expect(conversation.readsOnly).toBe(false);
    fake.configure(id, { readsOnly: true });
    expect(conversation.readsOnly).toBe(true);
    const late = new Conversation(() => 9_000);
    late.restore({ ...fake.snapshot(id), settings: { model: "sonnet", mode: "default", effort: null, readsOnly: true } });
    expect(late.readsOnly).toBe(true);
    expect(late.settings).toEqual({ model: "sonnet", mode: "default", effort: null });
    fake.configure(id, { readsOnly: false });
    expect(conversation.readsOnly).toBe(false);
  });

  it("draws a short exchange: the user's words, then the agent's", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "hello");
    expect(conversation.messages[M1].state).toBe("sent");
    expect(outline(conversation.entries)).toEqual([`you:${M1}`]);
    fake.turn(id, "hi there, how can I help?");
    expect(outline(conversation.entries)).toEqual([`you:${M1}`, "agent:1:text"]);
    const [text] = agentParts(conversation);
    expect(text).toMatchObject({ kind: "text", text: "hi there, how can I help?", done: true });
    expect(conversation.messages[M1].state).toBe("taken");
    expect(conversation.turns[1]).toMatchObject({ messages: [M1], outcome: "done", model: "sonnet" });
    expect(conversation.current).toBeNull();
    expect(conversation.state).toBe("idle");
    expect(conversation.waiting).toEqual([]);
  });

  it("shows a message as sending until the core says where it stands", () => {
    const { conversation } = played();
    conversation.sending(M1, "hello");
    expect(conversation.waiting.map((message) => [message.id, message.state])).toEqual([
      [M1, "sending"],
    ]);
    expect(conversation.entries).toEqual([]);
    conversation.sendFailed(M1, "there is nothing to send");
    expect(conversation.messages[M1]).toMatchObject({ state: "failed", error: "there is nothing to send" });
    conversation.forget(M1);
    expect(conversation.waiting).toEqual([]);
  });

  it("grows text as it streams and takes the whole when it comes", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "Hel", done: false });
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "lo, ", done: false });
    expect(agentParts(conversation)[0]).toMatchObject({ text: "Hello, ", done: false });
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "Hello, world", done: true });
    expect(agentParts(conversation)[0]).toMatchObject({ text: "Hello, world", done: true });
    // A piece after the whole changes nothing.
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "!", done: false });
    expect(agentParts(conversation)[0]).toMatchObject({ text: "Hello, world" });
  });

  it("marks a gap a skipped event left, and the whole mends it", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "one ", done: false });
    fake.skip(id, 4);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "six", done: false });
    expect(agentParts(conversation)[0]).toMatchObject({ text: "one six", gap: true });
    expect(conversation.skipped).toBe(4);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "one two three four five six", done: true });
    expect(agentParts(conversation)[0]).toMatchObject({
      text: "one two three four five six",
      gap: false,
      done: true,
    });
  });

  it("ends a block with no whole when its turn ends, gap and all", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.emit(id, { type: "thinking", block: "t1", parent: null, text: "hmm", done: false });
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "part", done: false });
    fake.skip(id, 1);
    fake.endTurn(id, "interrupted");
    const [thinking, text] = agentParts(conversation);
    expect(thinking).toMatchObject({ kind: "thinking", text: "hmm", done: true });
    expect(text).toMatchObject({ kind: "text", text: "part", done: true, gap: true });
    expect(conversation.turns[1].outcome).toBe("interrupted");
  });

  it("keeps a message sent during a turn waiting, and places it before the turn that answers it", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "first");
    fake.startTurn(id);
    send(M2, "and this too");
    expect(conversation.messages[M2].state).toBe("queued");
    expect(conversation.waiting.map((message) => message.id)).toEqual([M2]);
    expect(outline(conversation.entries)).toEqual([`you:${M1}`, "agent:1:"]);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "done with the first", done: true });
    // The turn ends; the next answers the waiting message.
    fake.endTurn(id);
    fake.turn(id, "and the second");
    expect(outline(conversation.entries)).toEqual([
      `you:${M1}`,
      "agent:1:text",
      `you:${M2}`,
      "agent:2:text",
    ]);
    expect(conversation.waiting).toEqual([]);
  });

  it("answers several waiting messages with one turn", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "one");
    fake.startTurn(id);
    send(M2, "two");
    send(M3, "three");
    fake.endTurn(id);
    fake.turn(id, "both");
    expect(outline(conversation.entries)).toEqual([
      `you:${M1}`,
      "agent:1:",
      `you:${M2}`,
      `you:${M3}`,
      "agent:2:text",
    ]);
    expect(conversation.turns[2].messages).toEqual([M2, M3]);
  });

  it("follows a message taken into the running turn with what the agent says after it", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "start");
    fake.startTurn(id);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "Working on it.", done: true });
    send(M2, "also this");
    fake.emit(id, { type: "turnStarted", messages: [M2] });
    expect(conversation.messages[M2].state).toBe("taken");
    fake.emit(id, { type: "text", block: "b2", parent: null, text: "Noted.", done: true });
    fake.endTurn(id);
    expect(outline(conversation.entries)).toEqual([
      `you:${M1}`,
      "agent:1:text",
      `you:${M2}`,
      "agent:1:text",
    ]);
    expect(conversation.turns[1].messages).toEqual([M1, M2]);
  });

  it("draws a dropped message where it was dropped, with why", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "start");
    fake.startTurn(id);
    send(M2, "never mind");
    fake.drop(id, M2, "the agent refused the message");
    expect(conversation.messages[M2]).toMatchObject({
      state: "dropped",
      error: "the agent refused the message",
      placed: true,
    });
    expect(conversation.waiting).toEqual([]);
  });

  it("draws a turn the agent began by itself with no message of the user's", () => {
    const { fake, conversation, id } = played();
    fake.turn(id, "The background build finished.");
    expect(outline(conversation.entries)).toEqual(["agent:1:text"]);
    expect(conversation.turns[1].messages).toEqual([]);
  });

  it("follows a tool call from its start, input and output to its result", () => {
    const { fake, conversation, id, send, tick } = played();
    send(M1, "test it");
    fake.startTurn(id);
    fake.emit(id, { type: "toolStarted", call: "c1", parent: null, name: "Bash", kind: "command" });
    fake.emit(id, { type: "toolInput", call: "c1", parent: null, delta: '{"command":', input: null, truncated: false });
    fake.emit(id, { type: "toolInput", call: "c1", parent: null, delta: '"npm test"}', input: null, truncated: false });
    let call = conversation.call("c1")!;
    expect(call).toMatchObject({ inputText: '{"command":"npm test"}', inputDone: false, done: false });
    fake.emit(id, { type: "toolInput", call: "c1", parent: null, delta: null, input: { command: "npm test" }, truncated: false });
    fake.emit(id, { type: "toolOutput", call: "c1", parent: null, delta: "PASS 3\n" });
    fake.emit(id, { type: "toolOutput", call: "c1", parent: null, delta: "PASS 4\n" });
    expect(conversation.call("c1")!.output).toBe("PASS 3\nPASS 4\n");
    tick(5000);
    fake.finishTool(id, "c1", "PASS 3\nPASS 4\n", {
      changes: [
        {
          path: "/repo/a.txt",
          kind: "update",
          to: null,
          hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: ["-a", "+b"] }],
          content: null,
          truncated: false,
        },
      ],
    });
    call = conversation.call("c1")!;
    expect(call).toMatchObject({
      input: { command: "npm test" },
      inputDone: true,
      done: true,
      error: false,
      result: "PASS 3\nPASS 4\n",
    });
    expect(call.changes[0].path).toBe("/repo/a.txt");
    expect(call.until - call.at).toBe(5000);
  });

  it("finishes a call its turn left open as failed, as the core says", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const call = fake.startTool(id, "Read", { file_path: "/repo/x" }, { kind: "read" });
    fake.endTurn(id, "interrupted");
    expect(conversation.call(call)).toMatchObject({ done: true, error: true, result: "" });
  });

  it("hangs a subagent's words, calls and tasks under the call that started it", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "explore");
    fake.startTurn(id);
    const agent = fake.startTool(id, "Task", { description: "Explore the code", prompt: "look" }, { kind: "agent" });
    const task = fake.task(id, agent, { description: "Explore the code", background: false });
    fake.turn(id, "Looking around.", { parent: agent });
    const read = fake.tool(id, "Read", { file_path: "/repo/x" }, "contents", { parent: agent, kind: "read" });
    fake.emit(id, { type: "taskProgress", task, call: agent, tool: "Read", description: null });
    expect(agentParts(conversation).map((part) => part.kind)).toEqual(["tool"]);
    const parent = conversation.call(agent)!;
    expect(parent.parts.map((part) => part.kind)).toEqual(["text", "tool"]);
    expect((parent.parts[1] as ToolCall).call).toBe(read);
    expect(parent.tasks.map((known) => [known.task, known.status, known.tool])).toEqual([
      [task, "running", "Read"],
    ]);
    fake.finishTask(id, task, "completed", "Found it");
    expect(parent.tasks[0]).toMatchObject({ status: "completed", summary: "Found it" });
    expect(conversation.tasks.map((known) => known.task)).toEqual([task]);
  });

  it("keeps a task no call started in the session's own list", () => {
    const { fake, conversation, id } = played();
    const task = fake.task(id, null, { kind: "shell", description: "npm run dev" });
    expect(conversation.tasks.map((known) => [known.task, known.kind, known.call])).toEqual([
      [task, "shell", null],
    ]);
  });

  it("lets a subagent it never saw start speak in a run of its own, with no turn left running", () => {
    const { fake, conversation, id } = played();
    fake.emit(id, { type: "text", block: "x", parent: "unknown-call", text: "late words", done: true });
    expect(outline(conversation.entries)).toEqual(["agent:1:text"]);
    expect(conversation.current).toBeNull();
    expect(conversation.working).toBe(false);
  });

  it("draws a plan once per run and changes it in place", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "plan");
    fake.startTurn(id);
    fake.plan(id, [
      { text: "Read", status: "active" },
      { text: "Write", status: "pending" },
    ]);
    fake.plan(id, [
      { text: "Read", status: "done" },
      { text: "Write", status: "active" },
    ]);
    const parts = agentParts(conversation);
    expect(parts.map((part) => part.kind)).toEqual(["plan"]);
    expect(parts[0]).toMatchObject({ steps: [{ status: "done" }, { status: "active" }] });
  });

  it("counts completed steps, holds between calls and keeps approval text separate", () => {
    const { conversation, fake, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const pending = { text: "Later", status: "pending" } as const;
    const active = { text: "Now", status: "active" } as const;
    const done = { text: "Read", status: "done" } as const;
    fake.plan(id, [pending, pending]);
    expect(currentSteps(conversation)).toBeNull();
    fake.plan(id, [pending, active, active, done, done]);
    expect(currentSteps(conversation)).toMatchObject({ count: "3 of 5", label: "Now" });
    fake.plan(id, [pending, done, pending, done, done]);
    expect(currentSteps(conversation)).toMatchObject({ count: "3 of 5", label: "Now" });
    fake.plan(id, [], "Approve this");
    expect(agentParts(conversation)).toHaveLength(2);
    fake.plan(id, [active, done, done]);
    const task = fake.task(id, null, { background: true });
    fake.endTurn(id);
    expect(currentSteps(conversation)).toMatchObject({ still: false, label: "Now" });
    fake.finishTask(id, task);
    expect(currentSteps(conversation)?.label).toBe("Ended with 1 of 3 steps left");
    send(M2, "continue");
    expect(currentSteps(conversation)).toBeNull();
    fake.startTurn(id);
    fake.plan(id, [done, active]);
    expect(currentSteps(conversation)?.count).toBe("2 of 2");
    fake.plan(id, []);
    expect(currentSteps(conversation)).toBeNull();
  });

  it("starts a fresh count and shows steps completed without an active update", () => {
    const { conversation, fake, id } = played();
    fake.startTurn(id);
    const pending = { text: "Next", status: "pending" } as const;
    const done = { text: "Old", status: "done" } as const;
    fake.plan(id, [done, { text: "Before", status: "active" }]);
    fake.plan(id, [done, { text: "Before", status: "done" }]);
    expect(currentSteps(conversation)?.label).toBe("All 2 steps done");
    fake.plan(id, [pending]);
    fake.plan(id, [pending, pending]);
    expect(currentSteps(conversation)).toBeNull();
    fake.plan(id, [pending, { text: "New", status: "done" }]);
    expect(currentSteps(conversation)).toMatchObject({ label: "New", count: "1 of 2", done: 1 });
    fake.plan(id, [pending, { text: "New", status: "active" }, pending]);
    fake.plan(id, [pending, { text: "New", status: "done" }, done]);
    expect(currentSteps(conversation)).toMatchObject({ label: "New", count: "2 of 3", done: 2 });
  });

  it("returns once the agent adds to a list it left unfinished", () => {
    const { conversation, fake, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const read = { text: "Read", status: "done" } as const;
    const later = { text: "Later", status: "pending" } as const;
    fake.plan(id, [read, later]);
    fake.endTurn(id);
    expect(currentSteps(conversation)?.label).toBe("Ended with 1 of 2 steps left");
    send(M2, "one more");
    fake.startTurn(id);
    expect(currentSteps(conversation)).toBeNull();
    fake.plan(id, [read, later, { text: "Added", status: "pending" }]);
    expect(currentSteps(conversation)).toMatchObject({ label: "Read", count: "1 of 3", still: false });
  });

  it("lets a finished list go with the turn that finished it, not one the agent begins after", () => {
    const { conversation, fake, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const done = { text: "Read", status: "done" } as const;
    fake.plan(id, [done, done]);
    expect(currentSteps(conversation)?.until).toBeNull();
    fake.endTurn(id);
    expect(currentSteps(conversation)?.until).not.toBeNull();
    fake.startTurn(id, []);
    expect(currentSteps(conversation)?.until).not.toBeNull();
  });

  it("keeps the line through a refusal and while a command runs on in the background", () => {
    const { conversation, fake, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.plan(id, [{ text: "Try", status: "active" }, { text: "Test", status: "pending" }]);
    send(M2, "more");
    fake.drop(id, M2, "refused");
    expect(currentSteps(conversation)?.label).toBe("Try");
    fake.task(id, null, { kind: "shell", background: true, description: "npm run dev" });
    fake.endTurn(id);
    expect(currentSteps(conversation)).toMatchObject({ label: "Try", count: "1 of 2", still: false });
  });

  describe("read from the middle of a turn", () => {
    const steps = (done: number) =>
      ["Read", "Write", "Test"].map((text, at) => ({ text, status: at < done ? "done" : at === done ? "active" : "pending" }) as const);
    const list = (done: number): IntegratedEventBody => ({ type: "plan", call: null, parent: null, text: null, steps: steps(done) });
    const text = (block: string): IntegratedEventBody => ({ type: "text", block, parent: null, text: block, done: true });
    const message = (id: string): IntegratedEventBody => ({ type: "message", message: id, state: "sent", error: null, text: id, images: [] });
    const running = { state: "working", turn: true, settings: { model: null, mode: null, effort: null }, efforts: [], ready: null, requests: [], messages: [], limits: null } as const;
    const items = (...events: IntegratedEventBody[]) => events.map((event, at) => ({ at: at + 1, event }));

    it("keeps the list past a message the turn took", () => {
      const conversation = new Conversation();
      conversation.lay({ items: items(text("a"), list(1), message(M2), text("b")), cut: true }, null);
      conversation.restore({ ...running, efforts: [], requests: [], messages: [] });
      expect(currentSteps(conversation)).toMatchObject({ count: "2 of 3", label: "Write" });
    });

    it("draws the list once where the start of the turn is read later", () => {
      const conversation = new Conversation();
      conversation.lay({ items: items(text("c"), list(2)), cut: true }, null);
      conversation.restore({ ...running, efforts: [], requests: [], messages: [] });
      const start = items(message(M1), { type: "turnStarted", messages: [M1] }, text("a"), list(0), text("b"), list(1));
      conversation.lay({ items: start, cut: false }, null);
      const lists = conversation.entries.flatMap((entry) => (entry.kind === "agent" ? entry.parts.filter((part) => part.kind === "plan") : []));
      expect(lists).toHaveLength(1);
      expect(currentSteps(conversation)).toMatchObject({ count: "3 of 3", label: "Test" });
    });
  });

  it("keeps child lists off the line, including a late child with no call", () => {
    const { conversation, fake, id } = played();
    fake.startTurn(id);
    const child = fake.startTool(id, "helper", {}, { kind: "agent" });
    for (const parent of [child, "unknown"]) {
      fake.emit(id, { type: "plan", parent, call: null, text: null,
        steps: [{ text: "First", status: "active" }, { text: "Next", status: "pending" }] });
    }
    expect(conversation.call(child)?.parts[0]?.kind).toBe("plan");
    expect(currentSteps(conversation)).toBeNull();
  });

  it("keeps a turn's diff", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.emit(id, { type: "turnDiff", diff: "--- a\n+++ b\n", truncated: false });
    expect(conversation.turn?.diff).toEqual({ diff: "--- a\n+++ b\n", truncated: false });
  });

  it("holds a permission request open until it is answered, and tells the call", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "touch it");
    fake.startTurn(id);
    const call = fake.startTool(id, "Bash", { command: "touch notes.txt" }, { kind: "command" });
    const request = fake.ask(id, "Bash", { command: "touch notes.txt" }, {
      call,
      session: "Bash(touch notes.txt) for the rest of this session",
      always: "Bash(touch notes.txt) in this project's uncommitted local settings",
    });
    expect(conversation.open.map((open) => open.request)).toEqual([request]);
    expect(conversation.state).toBe("asking");
    const asked = conversation.open[0].asked;
    expect(asked.type === "permissionAsked" && asked.choices.map((offer) => offer.choice)).toEqual([
      "allow",
      "allowSession",
      "allowAlways",
      "deny",
      "cancel",
    ]);
    conversation.answering(request, true);
    expect(conversation.open[0].answering).toBe(true);
    fake.answer(id, request, "allowSession");
    expect(conversation.open).toEqual([]);
    expect(conversation.call(call)!.answer).toEqual({ choice: "allowSession", message: null });
    expect(conversation.state).toBe("working");
  });

  it("closes a request the agent stopped waiting for", async () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const request = fake.ask(id, "Bash", { command: "rm -rf /tmp/x" });
    fake.interrupt(id);
    await Promise.resolve();
    expect(conversation.requests[0]).toMatchObject({ request, state: "withdrawn" });
    expect(conversation.open).toEqual([]);
    expect(conversation.turns[1].outcome).toBe("interrupted");
    // With no step to mark, a note says it was withdrawn.
    expect(conversation.entries.filter((entry) => entry.kind === "note").map((entry) => entry.kind === "note" && entry.text)).toEqual([
      "The agent withdrew its request to use Bash to run rm -rf /tmp/x before it was answered.",
    ]);
  });

  it("marks the step whose permission the agent withdrew", async () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const call = fake.startTool(id, "commandExecution", { command: "ls" }, { kind: "command" });
    const request = fake.ask(id, "commandExecution", { command: "ls" }, { call });
    fake.expire(id, request);
    await Promise.resolve();
    expect(conversation.call(call)!.withdrawn).toBe(true);
    expect(conversation.entries.some((entry) => entry.kind === "note")).toBe(false);
  });

  it("asks a question in the thread and draws the answer, a secret's left out", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "deploy");
    fake.startTurn(id);
    const request = fake.question(id, [
      { header: "Where", question: "Which stage?", options: [{ label: "dev", description: null }, { label: "prod", description: "careful" }], multiple: false },
      { header: null, question: "The token?", options: [], multiple: false, secret: true },
    ]);
    const part = agentParts(conversation).find((known) => known.kind === "question");
    expect(part).toMatchObject({ request, outcome: "open" });
    expect(conversation.open.map((open) => open.asked.type)).toEqual(["questionAsked"]);
    fake.reply(id, request, [["dev"], ["hunter2"]]);
    expect(agentParts(conversation).find((known) => known.kind === "question")).toMatchObject({
      outcome: "answered",
      answers: [["dev"], null],
    });
  });

  it("draws a question the user declined", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const request = fake.question(id, [{ header: null, question: "Sure?", options: [], multiple: false }]);
    fake.reply(id, request, null);
    expect(agentParts(conversation)[0]).toMatchObject({ kind: "question", outcome: "declined", answers: null });
  });

  it("draws a question the user's message settled in place of an answer, the message waiting once", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    const request = fake.question(id, [
      { header: null, question: "Which colour?", options: [{ label: "Red", description: null }], multiple: false },
    ]);
    conversation.sending(M2, "Green, and make it bold");
    fake.send(id, M2, "Green, and make it bold", [], [request]);
    expect(agentParts(conversation)[0]).toMatchObject({ kind: "question", outcome: "inChat", answers: null });
    expect(conversation.open).toEqual([]);
    expect(conversation.waiting.map((message) => [message.id, message.text])).toEqual([[M2, "Green, and make it bold"]]);
  });

  it("draws a compaction, asked for or because the context was full", async () => {
    const { fake, conversation, id } = played();
    fake.emit(id, { type: "compacting" });
    expect(conversation.compacting).toBe(true);
    expect(conversation.working).toBe(true);
    fake.emit(id, { type: "compacted", reason: "full", tokensBefore: 180_000, tokensAfter: 20_000 });
    expect(conversation.compacting).toBe(false);
    expect(conversation.entries.at(-1)).toMatchObject({
      kind: "compaction",
      done: true,
      reason: "full",
      tokensBefore: 180_000,
      tokensAfter: 20_000,
    });
    fake.compact(id);
    await Promise.resolve();
    expect(conversation.entries.filter((entry) => entry.kind === "compaction")).toHaveLength(2);
    expect(conversation.context).toEqual({ used: 10, size: 200_000 });
  });

  it("says a compaction that failed, or that its turn ended, did not compact", () => {
    const { fake, conversation, id } = played();
    fake.startTurn(id, []);
    fake.emit(id, { type: "compacting" });
    fake.emit(id, { type: "compactFailed", error: "Not enough messages to compact." });
    expect(conversation.compacting).toBe(false);
    expect(conversation.entries.at(-1)).toMatchObject({
      kind: "compaction",
      done: true,
      failed: true,
      error: "Not enough messages to compact.",
    });
    fake.endTurn(id);
    expect(conversation.working).toBe(false);
    fake.startTurn(id, []);
    fake.emit(id, { type: "compacting" });
    fake.endTurn(id);
    expect(conversation.compacting).toBe(false);
    expect(conversation.working).toBe(false);
    expect(conversation.entries.filter((entry) => entry.kind === "compaction")).toMatchObject([
      { failed: true, error: "Not enough messages to compact." },
      { done: true, failed: true, error: null },
    ]);
  });

  it("keeps the agent's commands as the last word on them says, a late window's too", () => {
    const { fake, conversation, id } = played();
    expect(conversation.ready?.commands.map((command) => command.name)).toContain("compact");
    const review = {
      name: "review",
      description: "Review a pull request",
      hint: "[pr]",
      skill: true,
      builtin: true,
      source: null,
    };
    fake.commands(id, [review]);
    expect(conversation.ready?.commands).toEqual([review]);
    expect(conversation.ready?.sessionId).toBe("integrated-session-1");
    const late = new Conversation(() => 0);
    late.restore(fake.snapshot(id));
    expect(late.ready?.commands).toEqual([review]);
  });

  it("draws notices and errors, and takes a retry off once the turn goes on", () => {
    const { fake, conversation, id, send } = played();
    fake.notice(id, "Fell back to Sonnet", "warning");
    send(M1, "go");
    fake.startTurn(id);
    fake.emit(id, { type: "retrying", message: "overloaded", attempt: 2, attempts: 10 });
    expect(conversation.turn?.retrying).toEqual({ message: "overloaded", attempt: 2, attempts: 10 });
    fake.emit(id, { type: "text", block: "b", parent: null, text: "ok", done: true });
    expect(conversation.turn?.retrying).toBeNull();
    fake.emit(id, { type: "error", kind: "protocol", message: "a line was too long" });
    expect(outline(conversation.entries)).toEqual([
      "note:warning:Fell back to Sonnet",
      `you:${M1}`,
      "agent:1:text",
      "note:error:a line was too long",
    ]);
  });

  it("says a turn the usage limit stopped, with its window and reset, until the next turn begins", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.emit(id, { type: "limitReached", window: "session", resetsAt: 5000 });
    fake.endTurn(id, "failed", "limit");
    expect(conversation.turns[1]?.limit).toEqual({ window: "session", resetsAt: 5000 });
    expect(conversation.stoppedAt).toEqual({ window: "session", resetsAt: 5000 });
    send(M2, "again");
    fake.startTurn(id);
    expect(conversation.stoppedAt).toBeNull();
    // A turn that fails without the limit is not said to be stopped by it.
    fake.endTurn(id, "failed", "broke");
    expect(conversation.turns[2]?.limit).toBeNull();
    expect(conversation.stoppedAt).toBeNull();
  });

  it("knows when the account is not signed in", () => {
    const { fake, conversation, id } = played();
    fake.emit(id, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    expect(conversation.notLoggedIn).toBe(true);
    expect(conversation.entries).toEqual([]);
  });

  it("follows a change of model", () => {
    const { fake, conversation, id } = played();
    fake.configure(id, { model: "haiku" });
    expect(conversation.settings.model).toBe("haiku");
    expect(conversation.efforts).toEqual([]);
  });

  it("closes everything when the session ends in the middle of a turn", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "half", done: false });
    const call = fake.startTool(id, "Bash", { command: "sleep 100" }, { kind: "command" });
    fake.ask(id, "Bash", { command: "sleep 100" }, { call });
    const task = fake.task(id, call, { kind: "shell" });
    send(M2, "hello?");
    fake.end(id, false);
    expect(conversation.ended).toEqual({ code: 1, clean: false });
    expect(conversation.turns[1]).toMatchObject({ outcome: "failed" });
    expect(conversation.current).toBeNull();
    expect(agentParts(conversation)[0]).toMatchObject({ text: "half", done: true });
    expect(conversation.call(call)).toMatchObject({ done: true, error: true });
    expect(conversation.open).toEqual([]);
    expect(conversation.tasks.find((known) => known.task === task)?.status).toBe("lost");
    expect(conversation.messages[M2]).toMatchObject({ state: "dropped", placed: true });
    expect(outline(conversation.entries).at(-1)).toBe("note:error:claude ended with code 1");
  });

  it("ends cleanly when stopped with nothing running", async () => {
    const { fake, conversation, id } = played();
    fake.stop(id);
    await Promise.resolve();
    expect(conversation.ended).toEqual({ code: 0, clean: true });
    expect(conversation.entries).toEqual([]);
  });

  it("starts again where it was after it ended", () => {
    const { fake, conversation, id } = played();
    fake.emit(id, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    fake.end(id, false);
    conversation.resumed();
    expect(conversation.ended).toBeNull();
    expect(conversation.notLoggedIn).toBe(false);
  });
});

describe("a conversation a window comes to late", () => {
  it("is rebuilt from the snapshot: state, settings, what waits and what is asked", () => {
    const { fake, id, send } = played();
    send(M1, "first");
    fake.startTurn(id);
    send(M2, "queued one");
    const request = fake.ask(id, "Bash", { command: "ls" });
    const snapshot = fake.snapshot(id);

    const late = new Conversation(() => 5_000);
    late.restore(snapshot);
    expect(late.late).toBe(true);
    expect(late.sessionId).toBe("integrated-session-1");
    expect(late.state).toBe("asking");
    expect(late.settings.model).toBe("sonnet");
    expect(late.current).not.toBeNull();
    expect(late.working).toBe(true);
    expect(late.open.map((open) => open.request)).toEqual([request]);
    // When it was asked is not known, only when this window heard of it.
    expect(late.open[0]).toMatchObject({ at: null, joined: 5_000 });
    expect(late.waiting.map((message) => [message.id, message.state, message.text])).toEqual([
      [M2, "queued", "queued one"],
    ]);
    // The events after it carry on from there.
    fake.answer(id, request, "allow");
    late.apply({ type: "answered", request, choice: "allow", answers: null, message: null });
    late.apply({ type: "text", block: "b9", parent: null, text: "listed", done: true });
    late.apply({ type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null });
    expect(late.open).toEqual([]);
    expect(late.current).toBeNull();
    expect(outline(late.entries)).toEqual(["agent:1:text"]);
  });

  it("lays the snapshot over the events heard while it was asked for", async () => {
    const { fake, id, send } = played();
    send(M1, "first");
    fake.startTurn(id);
    const gone = fake.ask(id, "Bash", { command: "ls" });
    const late = new Conversation(() => 5_000);
    // Heard before the snapshot answered: the request was then withdrawn,
    // and the turn ended, both before the snapshot.
    late.apply({ type: "state", state: "asking" });
    late.apply(fake.events.find((event) => event.type === "permissionAsked")! as never);
    fake.interrupt(id);
    await Promise.resolve();
    late.restore(fake.snapshot(id));
    expect(late.requests.find((known) => known.request === gone)?.state).toBe("withdrawn");
    expect(late.state).toBe("idle");
    expect(late.current).toBeNull();
  });

  it("keeps open a request asked after the snapshot and heard before it was laid", () => {
    const { fake, id, send } = played({}, "codex");
    send(M1, "check the toolchain");
    fake.startTurn(id);
    const late = new Conversation(() => 5_000);
    const heard: Parameters<Conversation["apply"]>[0][] = [];
    fake.subscribe((event) => {
      const { id: _id, ...body } = event;
      heard.push(body as never);
    });
    const snapshot = fake.snapshot(id);
    // Asked a moment after the snapshot was taken, as Codex asks to run a
    // command outside a sandbox that reads only, and heard first.
    const call = fake.startTool(id, "commandExecution", { command: "/bin/zsh -lc 'swift --version'" });
    const request = fake.ask(
      id,
      "commandExecution",
      { command: "/bin/zsh -lc 'swift --version'", cwd: "/repo", actions: [] },
      { call },
    );
    for (const event of heard) late.apply(event);
    late.restore(snapshot, heard);
    expect(late.open.map((open) => open.request)).toEqual([request]);
    expect(late.state).toBe("asking");
    expect(late.current).not.toBeNull();
  });

  it("takes the new content of a request asked again under the id of one still open, as the core does", () => {
    const { fake, conversation, id, send } = played({}, "codex");
    send(M1, "go");
    fake.startTurn(id);
    const request = fake.ask(id, "commandExecution", { command: "ls" });
    const asked = fake.events.findLast((event) => event.type === "permissionAsked")!;
    const { id: _id, seq: _seq, ...body } = asked;
    fake.emit(id, { ...(body as Extract<typeof body, { type: "permissionAsked" }>), input: { command: "rm -rf build" } });
    expect(conversation.open.map((open) => [open.request, open.asked.type === "permissionAsked" && open.asked.input])).toEqual([
      [request, { command: "rm -rf build" }],
    ]);
    // With another mark it is put anew, and no answer to it is on its way.
    conversation.answering(request, true);
    fake.emit(id, body as Extract<typeof body, { type: "permissionAsked" }>);
    expect(conversation.open[0].answering).toBe(true);
    fake.emit(id, { ...(body as Extract<typeof body, { type: "permissionAsked" }>), mark: "another" });
    expect(conversation.open[0].answering).toBe(false);
  });

  it("asks a settled id again as a request of its own, and an answer reaches only the request shown", () => {
    const { fake, conversation, id, send } = played({}, "codex");
    send(M1, "go");
    fake.startTurn(id);
    const old = fake.startTool(id, "commandExecution", { command: "ls" }, { kind: "command" });
    const request = fake.ask(id, "commandExecution", { command: "ls" }, { call: old });
    fake.answer(id, request, "allow");
    const asked = fake.events.findLast((event) => event.type === "permissionAsked")!;
    const { id: _id, seq: _seq, ...body } = asked;
    const now = fake.startTool(id, "commandExecution", { command: "rm -rf build" }, { kind: "command" });
    fake.emit(id, { ...(body as Extract<typeof body, { type: "permissionAsked" }>), call: now, input: { command: "rm -rf build" } });
    // The window shows the command now asked, never the one answered.
    expect(conversation.open.map((open) => open.asked.type === "permissionAsked" && open.asked.input)).toEqual([
      { command: "rm -rf build" },
    ]);
    fake.answer(id, request, "deny");
    const step = (call: string) => {
      const tools = conversation.entries.flatMap((entry) => (entry.kind === "agent" ? entry.parts : []));
      const found = tools.find((part) => part.kind === "tool" && part.call === call);
      return found?.kind === "tool" ? found.answer?.choice : undefined;
    };
    expect([step(old), step(now)]).toEqual(["allow", "deny"]);
    expect(conversation.open).toEqual([]);
  });

  it("leaves a settled question and its answers as they were when its id is asked again", () => {
    const { fake, conversation, id, send } = played({}, "codex");
    send(M1, "go");
    fake.startTurn(id);
    const request = fake.question(id, [{ header: "Old", question: "Keep it?", options: [], multiple: false }]);
    fake.reply(id, request, [["yes"]]);
    const asked = fake.events.findLast((event) => event.type === "questionAsked")!;
    const { id: _id, seq: _seq, ...body } = asked;
    const questions = [{ header: "New", question: "Drop it?", options: [], multiple: false, secret: false, other: true }];
    fake.emit(id, { ...(body as Extract<typeof body, { type: "questionAsked" }>), questions });
    const drawn = () =>
      conversation.entries
        .flatMap((entry) => (entry.kind === "agent" ? entry.parts : []))
        .flatMap((part) => (part.kind === "question" ? [[part.questions[0].question, part.outcome, part.answers]] : []));
    expect(drawn()).toEqual([
      ["Keep it?", "answered", [["yes"]]],
      ["Drop it?", "open", null],
    ]);
    fake.reply(id, request, [["no"]]);
    expect(drawn()).toEqual([
      ["Keep it?", "answered", [["yes"]]],
      ["Drop it?", "answered", [["no"]]],
    ]);
  });

  it("leaves a settled question as it was when a permission asked under its id is answered", () => {
    const conversation = new Conversation(() => 1_000);
    conversation.apply({ type: "turnStarted", messages: [] } as never);
    conversation.apply({
      type: "questionAsked",
      request: "0",
      call: null,
      parent: null,
      questions: [{ header: "Keep", question: "Keep it?", options: [], multiple: false, secret: false, other: true }],
    });
    conversation.apply({ type: "answered", request: "0", choice: "allow", answers: [["yes"]], message: null });
    for (const choice of ["deny", "allow"] as const) {
      conversation.apply({
        type: "permissionAsked",
        request: "0",
        call: null,
        parent: null,
        tool: "commandExecution",
        input: { command: "rm x" },
        truncated: false,
        description: null,
        path: null,
        readsOnly: false,
        choices: [{ choice: "allow", remembers: null, message: false }],
      } as never);
      conversation.apply({ type: "answered", request: "0", choice, answers: null, message: null });
    }
    const questions = conversation.entries
      .flatMap((entry) => (entry.kind === "agent" ? entry.parts : []))
      .flatMap((part) => (part.kind === "question" ? [[part.outcome, part.answers]] : []));
    expect(questions).toEqual([["answered", [["yes"]]]]);
  });

  it("draws a question the core put back after each of two restarts in one run of the agent", () => {
    const conversation = new Conversation(() => 1_000);
    const asked = (request: string, beforeRestart: boolean) =>
      conversation.apply({
        type: "questionAsked",
        request,
        call: null,
        parent: null,
        beforeRestart,
        questions: [{ header: "Which", question: "Which one?", options: [], multiple: false, secret: false, other: true }],
      });
    conversation.apply({ type: "turnStarted", messages: [] } as never);
    asked("a1b2-0", false);
    for (let restart = 0; restart < 2; restart++) {
      conversation.endedUnheard();
      conversation.ended = null;
      asked("restored:a1b2-0", true);
    }
    conversation.apply({ type: "answered", request: "restored:a1b2-0", choice: "allow", answers: [["yes"]], message: null });
    const runs = conversation.entries.flatMap((entry) => (entry.kind === "agent" ? [entry.parts] : []));
    const questions = runs.flat().filter((part) => part.kind === "question");
    expect(new Set(questions.map((part) => part.key)).size).toBe(questions.length);
    expect(questions.map((part) => [part.request, part.outcome])).toEqual([
      ["a1b2-0", "withdrawn"],
      ["restored:a1b2-0", "withdrawn"],
      ["restored:a1b2-0", "answered"],
    ]);
    for (const parts of runs) render(Parts, { props: { parts, root: null } });
    expect(screen.getAllByText("Which one?")).toHaveLength(3);
  });

  it("withdraws what it waits on when the window lets the run go", () => {
    const { fake, conversation, id, send } = played({}, "codex");
    send(M1, "go");
    fake.startTurn(id);
    fake.ask(id, "commandExecution", { command: "ls" });
    fake.question(id, [{ header: "Which", question: "Which one?", options: [], multiple: false }]);
    conversation.letGo();
    expect(conversation.open).toEqual([]);
    expect(conversation.requests.map((request) => request.state)).toEqual(["withdrawn", "withdrawn"]);
  });

  it("holds open every request the core holds, however the snapshot falls among the events heard with it", () => {
    // A small generator, so a failing run can be named by its seed.
    const random = (seed: number) => () => {
      seed = (seed * 1_103_515_245 + 12_345) % 2 ** 31;
      return seed / 2 ** 31;
    };
    for (let seed = 1; seed <= 300; seed++) {
      const next = random(seed);
      const { fake, id, send } = played({}, "codex");
      send(M1, "go");
      const late = new Conversation(() => 5_000);
      let heard: Parameters<Conversation["apply"]>[0][] | null = null;
      fake.subscribe((event) => {
        const { id: _id, ...body } = event;
        if (heard === null) late.apply(body as never);
        else heard.push(body as never);
      });
      const settled: Extract<Parameters<Conversation["apply"]>[0], { type: "permissionAsked" }>[] = [];
      const step = () => {
        const open = fake.snapshot(id).requests;
        const pick = next();
        if (pick < 0.15) fake.startTurn(id);
        else if (pick < 0.25) fake.endTurn(id);
        else if (pick < 0.5) fake.ask(id, "commandExecution", { command: `step ${seed}` });
        else if (pick < 0.6) fake.question(id, [{ header: "Which", question: "Which one?", options: [], multiple: false }]);
        else if (pick < 0.85 && open.length > 0) {
          const asked = open[Math.floor(next() * open.length)];
          fake.emit(id, next() < 0.5 ? { type: "withdrawn", request: asked.request } : { type: "answered", request: asked.request, choice: "allow", answers: null, message: null });
          if (asked.type === "permissionAsked") settled.push(asked);
        } else if (settled.length > 0) {
          // Asked again under an id already settled.
          fake.emit(id, settled[Math.floor(next() * settled.length)]);
        }
      };
      const before = Math.floor(next() * 6);
      const between = Math.floor(next() * 6);
      const after = Math.floor(next() * 6);
      for (let n = 0; n < before; n++) step();
      // The window begins to hold what it hears and asks for the snapshot.
      heard = [];
      for (let n = 0; n < between; n++) step();
      const snapshot = fake.snapshot(id);
      for (let n = 0; n < after; n++) step();
      for (const event of heard) late.apply(event);
      late.restore(snapshot, heard);
      const core = fake.snapshot(id);
      expect([seed, late.open.map((open) => open.request).sort()]).toEqual([
        seed,
        core.requests.map((asked) => asked.request).sort(),
      ]);
      expect([seed, late.state]).toEqual([seed, core.state]);
      expect([seed, late.current !== null]).toEqual([seed, core.turn]);
    }
  });

  it("is told of a message no window of its own sent", () => {
    const { fake, id } = played();
    const other = new Conversation(() => 7_000);
    fake.subscribe((event) => {
      const { id: _id, ...body } = event;
      other.apply(body as never);
    });
    fake.send(id, M1, "from the other window");
    fake.turn(id, "answered");
    expect(other.messages[M1]).toMatchObject({ text: "from the other window", state: "taken" });
    expect(outline(other.entries)).toEqual([`you:${M1}`, "agent:1:text"]);
  });
});

describe("a model changed during a turn", () => {
  it("is the one the next turn runs on, said only while the turn it was changed in runs", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "go");
    fake.startTurn(id);
    fake.configure(id, { model: "haiku" });
    expect(conversation.settings.model).toBe("haiku");
    expect(conversation.modelAfterTurn).toBe("haiku");
    fake.endTurn(id);
    expect(conversation.modelAfterTurn).toBeNull();
    fake.configure(id, { model: "sonnet" });
    expect(conversation.modelAfterTurn).toBeNull();
  });
});

describe("the order of events that could leave something running", () => {
  it("closes a block a late window heard of before the snapshot said a turn ran, when that turn ends", () => {
    const late = new Conversation(() => 9_000);
    // Heard while the snapshot was asked for: a piece of a block that began
    // before the window listened, with no turn start in sight.
    late.apply({ type: "text", block: "mid", parent: null, text: "half of it", done: false });
    late.restore({
      state: "working",
      turn: true,
      settings: { model: null, mode: null, effort: null },
      efforts: [],
      ready: null,
      requests: [],
      messages: [],
      limits: null,
    });
    expect(late.current).not.toBeNull();
    expect(late.entries.filter((entry) => entry.kind === "agent")).toHaveLength(1);
    late.apply({ type: "text", block: "mid", parent: null, text: " and the rest", done: false });
    late.apply({ type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null });
    const entry = late.entries.find((known) => known.kind === "agent");
    expect(entry?.kind === "agent" && entry.parts[0]).toMatchObject({ text: "half of it and the rest", done: true });
    expect(late.current).toBeNull();
  });

  it("closes such a block when the snapshot says no turn runs", () => {
    const late = new Conversation(() => 9_000);
    late.apply({ type: "text", block: "mid", parent: null, text: "half", done: false });
    late.restore({
      state: "idle",
      turn: false,
      settings: { model: null, mode: null, effort: null },
      efforts: [],
      ready: null,
      requests: [],
      messages: [],
      limits: null,
    });
    const entry = late.entries.find((known) => known.kind === "agent");
    expect(entry?.kind === "agent" && entry.parts[0]).toMatchObject({ done: true });
  });

  it("stops saying it stops once the state is told while no turn runs", () => {
    const { fake, conversation, id } = played();
    fake.task(id, null, { kind: "agent", description: "background look" });
    conversation.interrupting = true;
    fake.emit(id, { type: "state", state: "idle" });
    expect(conversation.interrupting).toBe(false);
  });

  it("is at rest at once when a stop ends a turn the agent has none for, and the waiting message starts the next", () => {
    const conversation = new Conversation(() => 1_000);
    const apply = (event: Parameters<Conversation["apply"]>[0]) => conversation.apply(event);
    apply({ type: "turnStarted", messages: [] });
    apply({ type: "state", state: "working" });
    apply({ type: "message", message: M1, state: "queued", error: null, text: "go on", images: [] });
    conversation.interrupting = true;
    // What the core tells of the stop, with nothing from the agent.
    apply({ type: "turnEnded", outcome: "interrupted", error: null, totalCostUsd: null, durationMs: null, usage: null });
    expect(conversation.interrupting).toBe(false);
    expect(conversation.current).toBeNull();
    apply({ type: "turnStarted", messages: [M1] });
    expect(conversation.messages[M1].state).toBe("taken");
    expect(conversation.interrupting).toBe(false);
  });

  it("gives a step its turn's end closed the result that comes later, and keeps one it has", () => {
    const conversation = new Conversation(() => 1_000);
    const apply = (event: Parameters<Conversation["apply"]>[0]) => conversation.apply(event);
    const finished = (output: string, error: boolean) =>
      apply({ type: "toolFinished", call: "c", parent: null, output, error, truncated: false, changes: [] });
    apply({ type: "turnStarted", messages: [] });
    apply({ type: "toolStarted", call: "c", parent: null, name: "commandExecution", kind: "command" });
    finished("", true);
    apply({ type: "turnEnded", outcome: "interrupted", error: null, totalCostUsd: null, durationMs: null, usage: null });
    finished("12 passed", false);
    expect(agentParts(conversation)[0]).toMatchObject({ done: true, error: false, result: "12 passed" });
    expect(conversation.current).toBeNull();
    finished("", true);
    expect(agentParts(conversation)[0]).toMatchObject({ error: false, result: "12 passed" });
  });
});

describe("what a conversation said before, read back", () => {
  type Items = Parameters<Conversation["lay"]>[0]["items"];
  const ended = {
    type: "turnEnded" as const,
    outcome: "done" as const,
    error: null,
    totalCostUsd: null,
    durationMs: null,
    usage: null,
  };
  /** A turn as it reads back: the message, its start on a model, a call
      left open or finished, and what the agent said. */
  function turn(at: number, message: string, options: { open?: boolean; call?: string } = {}): Items {
    const call = options.call ?? `c-${message}`;
    const items: Items = [
      { at, event: { type: "message", message, state: "sent", error: null, text: `asked ${message}`, images: [] } },
      { at, model: "claude-haiku-5-5", event: { type: "turnStarted", messages: [message] } },
      { at: at + 1, event: { type: "toolStarted", call, parent: null, name: "Bash", kind: "command" } },
      { at: at + 1, event: { type: "toolInput", call, parent: null, delta: null, input: { command: "ls" }, truncated: false } },
    ];
    if (options.open) return items;
    return [
      ...items,
      {
        at: at + 2,
        event: { type: "toolFinished", call, parent: null, output: "ok", error: false, truncated: false, changes: [] },
      },
      { at: at + 3, event: { type: "text", block: `b-${message}`, parent: null, text: `answered ${message}`, done: true } },
      { at: at + 3, event: ended },
    ];
  }

  it("draws each event at the time it happened, under the model its turn ran on", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.lay({ items: turn(5_000, "one"), cut: false }, null);
    expect(outline(conversation.entries)).toEqual(["you:one", "agent:1:tool,text"]);
    expect(conversation.messages.one).toMatchObject({ text: "asked one", at: 5_000, placed: true, state: "taken" });
    expect(conversation.turns[1]).toMatchObject({ model: "claude-haiku-5-5", startedAt: 5_000, endedAt: 5_003, outcome: "done" });
    const [call, text] = agentParts(conversation);
    expect(call).toMatchObject({ at: 5_001, until: 5_002, done: true, result: "ok" });
    expect(text).toMatchObject({ at: 5_003, text: "answered one" });
    expect(conversation.current).toBeNull();
    expect(conversation.earlier).toBe("read");
  });

  it("marks this run after all of it when all of it is from before, and at the top when there is nothing", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.lay({ items: [...turn(1_000, "one"), ...turn(2_000, "two")], cut: false }, { at: 9_000, since: null });
    expect(conversation.began).toEqual({ after: conversation.entries.at(-1)!.key, at: 9_000 });
    const empty = new Conversation(() => 99_000);
    empty.lay({ items: [], cut: false }, { at: 9_000, since: null });
    expect(empty.began).toEqual({ after: null, at: 9_000 });
    // With no run begun, all of it is from before and no line is drawn.
    const none = new Conversation(() => 99_000);
    none.lay({ items: turn(1_000, "one"), cut: false }, { at: null, since: null });
    expect(none.began).toBeNull();
  });

  it("goes above the line drawn while it was read, all of it from before, the turn it left open over", () => {
    const { fake, conversation, id, send } = played();
    conversation.beganAbove(7_000);
    send(M1, "hi");
    fake.turn(id, "hello");
    conversation.lay({ items: turn(1_000, "one", { open: true }), cut: false }, { at: null, since: null });
    expect(outline(conversation.entries)).toEqual(["you:one", "agent:2:tool", `you:${M1}`, "agent:1:text"]);
    expect(conversation.began).toEqual({ after: conversation.entries[1].key, at: 7_000 });
    expect(conversation.call("c-one")).toMatchObject({ done: true, error: true });
    expect(conversation.current).toBeNull();
    expect(conversation.working).toBe(false);
  });

  it("puts a line under what was said before, above where this run began, whether it was read yet or not", () => {
    const text = (conversation: Conversation) =>
      conversation.entries.flatMap((one) => (one.kind === "reread" ? [one.text] : []));
    // On its way: the line waits, and goes under what is read.
    const loading = new Conversation(() => 99_000);
    loading.earlier = "loading";
    loading.beganAbove(7_000);
    loading.lineUnderEarlier("Stopped for the restart");
    expect(loading.entries).toEqual([]);
    loading.lay({ items: turn(1_000, "one", { open: true }), cut: false }, { at: null, since: null });
    expect(outline(loading.entries)).toEqual(["you:one", "agent:1:tool", "reread:Stopped for the restart"]);
    expect(loading.began).toEqual({ after: loading.entries.at(-1)!.key, at: 7_000 });
    expect(loading.current).toBeNull();
    // The call the turn was on stopped with it rather than failed.
    expect(loading.call("c-one")).toMatchObject({ done: true, error: false });
    // Read already, with this run's line under it: the line goes above it.
    const read = new Conversation(() => 99_000);
    read.lay({ items: turn(1_000, "one"), cut: false }, null);
    read.beganHere(7_000);
    read.lineUnderEarlier("Stopped for the restart");
    expect(read.began).toEqual({ after: read.entries.at(-1)!.key, at: 7_000 });
    expect(text(read)).toEqual(["Stopped for the restart"]);
    // Not read: the line stands at the top.
    const unread = new Conversation(() => 99_000);
    unread.earlier = "loading";
    unread.lineUnderEarlier("Stopped for the restart");
    unread.unread(null);
    expect(text(unread)).toEqual(["Stopped for the restart"]);
  });

  it("draws no line for a run whose earlier messages were not read", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.beganAbove(7_000);
    conversation.earlier = "loading";
    conversation.unread("Codex does not have this conversation");
    expect(conversation.earlier).toBe("unread");
    expect(conversation.earlierWhy).toBe("Codex does not have this conversation");
    expect(conversation.began).toBeNull();
    // Read after all, there is no why.
    conversation.lay({ items: [], cut: false }, null);
    expect(conversation.earlierWhy).toBeNull();
  });

  it("draws the kept team lines where they stood, each before what was said after it", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.keptTeamLines = () => [
      { text: "Left Quick fix here", at: 6_000 },
      { text: "Leads Quick fix from here", at: 3_000 },
    ];
    conversation.lay({ items: [...turn(1_000, "one"), ...turn(5_000, "two")], cut: false }, { at: 8_000, since: null });
    expect(outline(conversation.entries)).toEqual([
      "you:one",
      "agent:1:tool,text",
      "team:Leads Quick fix from here",
      "you:two",
      "agent:2:tool,text",
      "team:Left Quick fix here",
    ]);
    expect(conversation.entries.filter((entry) => entry.kind === "team").map((entry) => entry.at)).toEqual([3_000, 6_000]);
    // The line where this run began stands under the last of them.
    expect(conversation.began).toEqual({ after: conversation.entries.at(-1)!.key, at: 8_000 });
  });

  it("puts a line where the user forgot a secret, by its name alone", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.lay({ items: turn(1_000, "one"), cut: false }, null);
    conversation.forgotLine("DB_PASSWORD", "Claude", 7_000);
    expect(outline(conversation.entries)).toEqual(["you:one", "agent:1:tool,text", "forgot:DB_PASSWORD"]);
    expect(conversation.entries.at(-1)).toMatchObject({ kind: "forgot", name: "DB_PASSWORD", agent: "Claude", at: 7_000 });
  });

  it("draws a kept team line once, where the thread already draws it", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.teamLine("Leads Quick fix from here", 3_000);
    conversation.keptTeamLines = () => [{ text: "Leads Quick fix from here", at: 3_000 }];
    conversation.lay({ items: turn(1_000, "one"), cut: false }, null);
    expect(outline(conversation.entries)).toEqual(["you:one", "agent:1:tool,text", "team:Leads Quick fix from here"]);
  });

  it("draws the kept team lines above what the thread holds where what was said before was not read", () => {
    const { fake, conversation, id, send } = played();
    conversation.keptTeamLines = () => [{ text: "Leads Quick fix from here", at: 3_000 }];
    send(M1, "hi");
    fake.turn(id, "hello");
    conversation.unread("Codex does not have this conversation");
    expect(outline(conversation.entries)).toEqual(["team:Leads Quick fix from here", `you:${M1}`, "agent:1:text"]);
  });

  it("marks this run before the first of the main thread's events from when it began", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.lay({ items: [...turn(1_000, "one"), ...turn(5_000, "two")], cut: false }, { at: 4_000, since: 4_000 });
    expect(outline(conversation.entries)).toEqual(["you:one", "agent:1:tool,text", "you:two", "agent:2:tool,text"]);
    expect(conversation.began).toEqual({ after: conversation.entries[1].key, at: 4_000 });
    // A run that began before anything was said has nothing before it.
    const all = new Conversation(() => 99_000);
    all.lay({ items: turn(5_000, "two"), cut: false }, { at: 4_000, since: 4_000 });
    expect(all.began).toBeNull();
  });

  it("is laid above what the thread already holds, the turn that runs left running", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "hi");
    fake.startTurn(id);
    fake.emit(id, { type: "text", block: "live", parent: null, text: "work", done: false });
    const running = conversation.current;
    conversation.lay({ items: [...turn(1_000, "one"), ...turn(2_000, "two", { open: true })], cut: false }, null);
    expect(outline(conversation.entries)).toEqual([
      "you:one",
      "agent:2:tool,text",
      "you:two",
      "agent:3:tool",
      `you:${M1}`,
      "agent:1:text",
    ]);
    expect(conversation.current).toBe(running);
    // The turn that was read with no end is over, its call left as it was.
    expect(conversation.turns[3].endedAt).not.toBeNull();
    fake.emit(id, { type: "text", block: "live", parent: null, text: "work done", done: true });
    fake.endTurn(id);
    expect(agentParts(conversation).map((part) => (part.kind === "text" ? part.text : part.kind))).toEqual(["work done"]);
  });

  it("draws once what it both read and heard, by its id", () => {
    const { fake, conversation, id, send } = played();
    send(M1, "hi");
    fake.startTurn(id);
    fake.emit(id, { type: "toolStarted", call: "c-1", parent: null, name: "Bash", kind: "command" });
    fake.emit(id, { type: "text", block: "b-1", parent: null, text: "said", done: true });
    conversation.lay(
      {
        items: [
          { at: 1, event: { type: "message", message: M1, state: "sent", error: null, text: "hi", images: [] } },
          { at: 1, event: { type: "turnStarted", messages: [M1] } },
          { at: 2, event: { type: "toolStarted", call: "c-1", parent: null, name: "Bash", kind: "command" } },
          { at: 3, event: { type: "text", block: "b-1", parent: null, text: "said", done: true } },
        ],
        cut: false,
      },
      null,
    );
    const drawn = conversation.entries.filter((entry) => entry.kind === "user" || (entry.kind === "agent" && entry.parts.length > 0));
    expect(outline(drawn)).toEqual([`you:${M1}`, "agent:1:tool,text"]);
  });

  it("leaves a last turn with no end to the snapshot, and ends it with its calls failed when all of it is from before", () => {
    const reloaded = new Conversation(() => 99_000);
    reloaded.lay({ items: turn(1_000, "one", { open: true }), cut: false }, null);
    expect(reloaded.current).toBe(1);
    expect(reloaded.call("c-one")?.done).toBe(false);
    reloaded.restore({
      state: "idle",
      turn: false,
      settings: { model: null, mode: null, effort: null },
      efforts: [],
      ready: null,
      requests: [],
      messages: [],
      limits: null,
    });
    expect(reloaded.current).toBeNull();

    const resumed = new Conversation(() => 99_000);
    resumed.lay({ items: turn(1_000, "one", { open: true }), cut: false }, { at: 9_000, since: null });
    expect(resumed.current).toBeNull();
    expect(resumed.call("c-one")).toMatchObject({ done: true, error: true });
  });

  it("says when the start of the conversation was left out, and no longer that it was not read", () => {
    const conversation = new Conversation(() => 99_000);
    conversation.late = true;
    conversation.lay({ items: turn(1_000, "one"), cut: true }, null);
    expect(conversation.earlierCut).toBe(true);
    expect(conversation.late).toBe(false);
  });

  it("marks where a run began after what the thread holds, and not in an empty thread", () => {
    const { fake, conversation, id, send } = played();
    conversation.beganHere(5);
    expect(conversation.began).toBeNull();
    send(M1, "hi");
    fake.turn(id, "hello");
    conversation.beganHere(7);
    expect(conversation.began).toEqual({ after: conversation.entries.at(-1)!.key, at: 7 });
  });
});

describe("a conversation nothing has been said in", () => {
  it("is untouched until a message is sent, and stays so for a note the agent made as it started", () => {
    const { fake, conversation, id, send } = played();
    expect(conversation.untouched).toBe(true);
    fake.emit(id, { type: "notice", level: "warning", message: "A hook failed to load" });
    expect(conversation.untouched).toBe(true);
    send(M1, "hello");
    expect(conversation.untouched).toBe(false);
  });

  it("starts again with nothing of its last run, keeping what the same agent offers and the mode chosen", () => {
    const { fake, conversation, id } = played();
    fake.emit(id, { type: "notice", level: "warning", message: "A hook failed to load" });
    conversation.settings = { ...conversation.settings, mode: "plan" };
    conversation.restarted("fable", true);
    expect(conversation.entries).toEqual([]);
    expect(conversation.sessionId).toBeNull();
    expect(conversation.settings).toMatchObject({ model: "fable", mode: "plan" });
    expect(conversation.ready?.models.length).toBeGreaterThan(0);
    expect(conversation.untouched).toBe(true);
    conversation.restarted(null, false);
    expect(conversation.ready).toBeNull();
    expect(conversation.settings).toEqual({ model: null, mode: null, effort: null });
  });
});

describe("a command of the user's", () => {
  const C1 = "c1111111-1111-4111-8111-111111111111";
  const C2 = "c2222222-2222-4222-8222-222222222222";
  const C3 = "c3333333-3333-4333-8333-333333333333";

  it("runs at once, streams its output, and the output it ends with replaces what streamed", () => {
    const { fake, conversation, id, run } = played();
    run(C1, "npm test");
    expect(conversation.commands[C1]).toMatchObject({ text: "npm test", state: "running", output: "" });
    expect(outline(conversation.entries)).toEqual([`command:${C1}`]);
    expect(conversation.commandRunning?.id).toBe(C1);
    expect(conversation.commanding).toBe(true);
    // The session stays as it was while a command runs.
    expect(conversation.state).toBe("idle");
    expect(conversation.working).toBe(false);
    fake.commandOutput(id, C1, "PASS 1\n");
    fake.skip(id, 1);
    fake.commandOutput(id, C1, "PASS 3\n");
    expect(conversation.commands[C1]).toMatchObject({ output: "PASS 1\nPASS 3\n", gap: true });
    fake.finishCommand(id, C1, { exitCode: 1, output: "PASS 1\nPASS 2\nPASS 3\nFAIL 4\n", truncated: true });
    expect(conversation.commands[C1]).toMatchObject({
      state: "done",
      exitCode: 1,
      output: "PASS 1\nPASS 2\nPASS 3\nFAIL 4\n",
      truncated: true,
      gap: false,
    });
    expect(conversation.commandRunning).toBeNull();
    expect(conversation.commanding).toBe(false);
    expect(conversation.below).toEqual([]);
  });

  it("runs while a Claude Code turn does, and takes its place in the thread once the turn ends", () => {
    const { fake, conversation, id, send, run } = played();
    send(M1, "look around");
    fake.startTurn(id);
    fake.emit(id, { type: "text", block: "b1", parent: null, text: "Looking.", done: true });
    run(C1, "git status");
    expect(conversation.commands[C1].state).toBe("running");
    expect(conversation.below.map((item) => item.kind)).toEqual(["command"]);
    fake.finishCommand(id, C1, { output: "clean\n" });
    expect(outline(conversation.entries)).toEqual([`you:${M1}`, "agent:1:text"]);
    fake.endTurn(id);
    expect(outline(conversation.entries)).toEqual([`you:${M1}`, "agent:1:text", `command:${C1}`]);
    expect(conversation.below).toEqual([]);
  });

  it("waits behind a Codex turn, can be taken back while it does, and runs once the turn ends", () => {
    const { fake, conversation, id, send, run } = played({}, "codex");
    send(M1, "look around");
    fake.startTurn(id);
    run(C1, "ls");
    expect(conversation.commands[C1].state).toBe("queued");
    expect(conversation.commanding).toBe(true);
    fake.withdraw(id, C1);
    expect(conversation.commands[C1]).toBeUndefined();
    expect(conversation.order).not.toContain(C1);
    run(C2, "pwd");
    expect(conversation.below.map((item) => item.kind === "command" && item.command.state)).toEqual(["queued"]);
    fake.endTurn(id);
    expect(conversation.commands[C2].state).toBe("running");
    expect(outline(conversation.entries)).toEqual([`you:${M1}`, "agent:1:", `command:${C2}`]);
    // Once it runs, it cannot be taken back.
    expect(() => fake.withdraw(id, C2)).toThrow("the command runs already");
  });

  it("runs one at a time, the next once the one before is over", async () => {
    const { fake, conversation, id, run } = played();
    run(C1, "sleep 5");
    run(C2, "echo two");
    expect([conversation.commands[C1].state, conversation.commands[C2].state]).toEqual(["running", "queued"]);
    fake.stopCommand(id, C1);
    await Promise.resolve();
    expect(conversation.commands[C1].state).toBe("stopped");
    expect(conversation.commands[C2].state).toBe("running");
    expect(outline(conversation.entries)).toEqual([`command:${C1}`, `command:${C2}`]);
  });

  it("says a command could not run, or ran too long", () => {
    const { fake, conversation, id, run } = played();
    run(C1, "nosuch");
    fake.finishCommand(id, C1, { state: "failed", error: "nosuch: command not found" });
    expect(conversation.commands[C1]).toMatchObject({ state: "failed", error: "nosuch: command not found", exitCode: null });
    run(C2, "sleep 900");
    fake.finishCommand(id, C2, { state: "timedOut" });
    expect(conversation.commands[C2]).toMatchObject({ state: "timedOut", exitCode: null });
  });

  it("is dropped when the session ends before it is over", () => {
    const { fake, conversation, id, run } = played();
    run(C1, "sleep 5");
    run(C2, "echo two");
    fake.end(id);
    expect(conversation.commands[C1]).toMatchObject({ state: "dropped", error: "the session ended while it ran" });
    expect(conversation.commands[C2]).toMatchObject({ state: "dropped", error: "the session ended before it ran" });
    expect(conversation.commanding).toBe(false);
    expect(outline(conversation.entries).slice(0, 2)).toEqual([`command:${C1}`, `command:${C2}`]);
  });

  it("stays under the thread when the core refused it, until it is put back", () => {
    const { conversation } = played();
    conversation.running(C1, "ls");
    expect(conversation.commands[C1].state).toBe("sending");
    conversation.runFailed(C1, "the session is not running");
    expect(conversation.commands[C1]).toMatchObject({ state: "unsent", error: "the session is not running" });
    expect(conversation.commanding).toBe(false);
    expect(conversation.below.map((item) => item.kind)).toEqual(["command"]);
    conversation.forget(C1);
    expect(conversation.commands[C1]).toBeUndefined();
    expect(conversation.below).toEqual([]);
  });

  it("is told of a command another window ran", () => {
    const { fake, conversation, id } = played();
    fake.run(id, C1, "make");
    expect(conversation.commands[C1]).toMatchObject({ text: "make", state: "running" });
    expect(outline(conversation.entries)).toEqual([`command:${C1}`]);
  });

  it("comes to a late window from the snapshot, a running one with its output so far", () => {
    const { fake, id, run } = played();
    run(C1, "npm run build");
    fake.commandOutput(id, C1, "building\n");
    run(C2, "npm test");
    const late = new Conversation(() => 5_000);
    late.restore(fake.snapshot(id));
    expect(late.commands[C1]).toMatchObject({ state: "running", output: "building\n", at: null });
    expect(late.commands[C2]).toMatchObject({ state: "queued", output: "" });
    late.apply({ type: "commandOutput", command: C1, delta: "built\n" });
    expect(late.commands[C1].output).toBe("building\nbuilt\n");
  });

  it("reads back from the transcript where it ran", async () => {
    const { fake, id, send, run } = played();
    send(M1, "hello");
    fake.turn(id, "hi");
    run(C3, "ls");
    fake.finishCommand(id, C3, { output: "a\nb\n" });
    send(M2, "thanks");
    fake.turn(id, "welcome");
    const read = new Conversation(() => 99_000);
    const history = await fake.history({ agent: "claude-code", project: "/repo", session: "integrated-session-1" });
    read.lay(history!, null);
    expect(outline(read.entries)).toEqual([`you:${M1}`, "agent:1:text", `command:${C3}`, `you:${M2}`, "agent:2:text"]);
    expect(read.commands[C3]).toMatchObject({ text: "ls", state: "done", exitCode: 0, output: "a\nb\n" });
  });
});

describe("the messages a usage limit left unanswered", () => {
  const refused = (play: ReturnType<typeof played>, message: string, text: string) => {
    play.send(message, text);
    play.fake.startTurn(play.id);
    play.fake.emit(play.id, { type: "limitReached", window: "session", resetsAt: 5000 });
    play.fake.endTurn(play.id, "failed", "You've hit your limit");
  };

  it("are those of the refused turns since the last that ended otherwise, oldest first", () => {
    const play = played();
    play.send(M1, "Done before.");
    play.fake.turn(play.id, "ok");
    expect(play.conversation.unanswered()).toEqual([]);
    refused(play, M2, "Build it.");
    refused(play, M3, "Also add tests.");
    expect(play.conversation.unanswered().map((said) => said.text)).toEqual(["Build it.", "Also add tests."]);
  });

  it("are none while a turn runs or a message is on its way, and end where one that carried them is answered", () => {
    const play = played();
    refused(play, M1, "Build it.");
    const carrier = (said: { id: string }) => said.id === M2;
    play.conversation.sending(M2, "Go on.");
    expect(play.conversation.unanswered(carrier)).toEqual([]);
    play.fake.send(play.id, M2, "Go on.");
    expect(play.conversation.unanswered(carrier)).toEqual([]);
    play.fake.startTurn(play.id);
    expect(play.conversation.unanswered(carrier)).toEqual([]);
    play.fake.endTurn(play.id, "done");
    expect(play.conversation.unanswered(carrier)).toEqual([]);
  });

  it("are known while a message aside from them is on its way or running, and stay after its turn", () => {
    const play = played();
    refused(play, M1, "Build it.");
    const aside = (said: { id: string }) => said.id === M2;
    const none = () => false;
    play.tick(5_000_000);
    play.conversation.sending(M2, "/compact");
    expect(play.conversation.unanswered(none, aside).map((said) => said.id)).toEqual([M1]);
    play.fake.send(play.id, M2, "/compact");
    expect(play.conversation.unanswered(none, aside).map((said) => said.id)).toEqual([M1]);
    play.fake.startTurn(play.id);
    expect(play.conversation.unanswered(none, aside).map((said) => said.id)).toEqual([M1]);
    play.fake.endTurn(play.id, "done");
    expect(play.conversation.unanswered(none, aside).map((said) => said.id)).toEqual([M1]);
  });

  it("take in a message aside from them that the limit refused", () => {
    const play = played();
    const aside = (said: { id: string }) => said.id === M2;
    refused(play, M1, "Build it.");
    refused(play, M2, "/review the diff");
    expect(play.conversation.unanswered(() => false, aside).map((said) => said.id)).toEqual([M1, M2]);
    const alone = played();
    refused(alone, M2, "/review the diff");
    expect(alone.conversation.unanswered(() => false, aside).map((said) => said.id)).toEqual([M2]);
  });

  it("stay after a turn answered before the reset that did not carry them", () => {
    const play = played();
    refused(play, M1, "Build it.");
    play.send(M2, "Go on.");
    play.fake.turn(play.id, "ok");
    expect(play.conversation.unanswered().map((said) => said.id)).toEqual([M1]);
  });

  it("end at a turn answered after the reset where none carried them", () => {
    const play = played();
    refused(play, M1, "Build it.");
    play.tick(5_000_000);
    play.send(M2, "Go on.");
    play.fake.turn(play.id, "ok");
    expect(play.conversation.unanswered()).toEqual([]);
  });

  it("take in a turn of the agent's own the limit refused, and stay after one of its own it finished", () => {
    const play = played();
    refused(play, M1, "Build it.");
    play.fake.emit(play.id, { type: "turnStarted", messages: [] });
    play.fake.emit(play.id, { type: "limitReached", window: "session", resetsAt: 5000 });
    play.fake.endTurn(play.id, "failed", "You've hit your limit");
    expect(play.conversation.unanswered().map((said) => said.text)).toEqual(["Build it."]);
    play.fake.emit(play.id, { type: "turnStarted", messages: [] });
    play.fake.endTurn(play.id);
    expect(play.conversation.unanswered().map((said) => said.text)).toEqual(["Build it."]);
  });

  it("take in a turn that failed or was stopped after the limit, with its own message", () => {
    const play = played();
    refused(play, M1, "Build it.");
    play.send(M2, "Go on.");
    play.fake.startTurn(play.id);
    play.fake.endTurn(play.id, "failed", "API Error: 529 overloaded");
    play.send(M3, "And the docs.");
    play.fake.startTurn(play.id);
    play.fake.endTurn(play.id, "interrupted");
    expect(play.conversation.unanswered().map((said) => said.id)).toEqual([M1, M2, M3]);
  });

  it("take in a message the core dropped after the limit", () => {
    const play = played();
    refused(play, M1, "Build it.");
    play.send(M2, "Go on.");
    play.fake.drop(play.id, M2, "the message was not taken in time");
    expect(play.conversation.unanswered().map((said) => said.id)).toEqual([M1, M2]);
  });

  it("take in a message the core holds no more once it says it is idle, so it blocks no carrying", () => {
    const play = played();
    refused(play, M1, "Build it.");
    play.send(M2, "Go on.");
    expect(play.conversation.unanswered()).toEqual([]);
    play.fake.emit(play.id, { type: "state", state: "idle" });
    expect(play.conversation.unanswered().map((said) => said.id)).toEqual([M1, M2]);
  });

  it("go back to the next send when the message that carried them fails, while another was sent, each once", () => {
    const play = played();
    const carrier = (said: { text: string }) => carries(said.text);
    refused(play, M1, "Build it.");
    const backlog = play.conversation.unanswered(carrier);
    expect(backlog.map((said) => said.id)).toEqual([M1]);
    const second = `${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on.`;
    play.conversation.sending(M2, second);
    for (const said of backlog) play.conversation.wentWith(said.id);
    // Sent while the first was on its way, so it carries nothing.
    expect(play.conversation.unanswered(carrier)).toEqual([]);
    play.send(M3, "And the docs.");
    play.conversation.sendFailed(M2, "the session is not running");
    play.fake.startTurn(play.id);
    play.fake.endTurn(play.id, "done");
    const next = play.conversation.unanswered(carrier);
    expect(next.map((said) => said.id)).toEqual([M2]);
    const words = next.flatMap((said) => [
      ...carriedBy(said.text, said.images),
      typedWords(said.text, said.images, ["Go on.".length, 0])!,
    ]);
    expect(words.map((said) => said.text)).toEqual(["Build it.", "Go on."]);
    const M4 = "44444444-4444-4444-8444-444444444444";
    play.send(M4, `${unansweredNote(words.map((said) => ({ text: said.text, images: 0 })))}\n\nThanks.`);
    for (const said of next) play.conversation.wentWith(said.id);
    expect(play.conversation.messages[M2]).toMatchObject({ state: "taken", placed: true });
    expect(play.conversation.below).toEqual([]);
    play.fake.startTurn(play.id);
    play.fake.endTurn(play.id, "done");
    expect(play.conversation.unanswered(carrier)).toEqual([]);
  });

  it("are known again from a history laid after a reload, without stopping the conversation", async () => {
    const play = played();
    play.send(M1, "Done before.");
    play.fake.turn(play.id, "ok");
    refused(play, M2, "Build it.");
    refused(play, M3, "Also add tests.");
    const read = new Conversation(() => 99_000);
    const history = await play.fake.history({ agent: "claude-code", project: "/repo", session: "integrated-session-1" });
    read.lay(history!, null);
    expect(read.unanswered().map((said) => [said.id, said.text])).toEqual([
      [M2, "Build it."],
      [M3, "Also add tests."],
    ]);
    expect(read.stoppedAt).toBeNull();
  });
});

describe("a conversation read again from its machine", () => {
  it("marks the place after the message the cut-off turn answered", () => {
    const { conversation, send, tick } = played();
    send(M1, "first");
    tick();
    send(M2, "second");
    conversation.readAgainAt(1, "Read again from box");
    const drawn = outline(conversation.entries);
    expect(drawn.indexOf("reread:Read again from box")).toBe(drawn.indexOf(`you:${M1}`) + 1);
  });

  it("marks the end when it holds fewer messages than before", () => {
    const { conversation, send } = played();
    send(M1, "first");
    conversation.readAgainAt(3, "Read again from box");
    expect(outline(conversation.entries).at(-1)).toBe("reread:Read again from box");
  });

  it("says at its end why it stopped before it was taken up again", () => {
    const { conversation, send } = played();
    send(M1, "first");
    conversation.lineAtEnd("Stopped for the update");
    expect(outline(conversation.entries).at(-1)).toBe("reread:Stopped for the update");
  });
});

it("attaches a live MCP view to its completed step and keeps the text result", () => {
  const { fake, conversation, id, send } = played({}, "codex");
  send(M1, "echo");
  fake.startTurn(id);
  const call = fake.startTool(id, "mcp__demo__echo", {}, { kind: "mcp" });
  const app = { type: "mcpApp", call, token: "view", server: "demo" } as const;
  conversation.apply(app);
  expect(conversation.call(call)?.app).toBeUndefined();
  fake.finishTool(id, call, "echoed");
  fake.endTurn(id);
  conversation.apply(app);
  const step = conversation.call(call)!;
  expect(step).toMatchObject({ result: "echoed", app: { token: "view", server: "demo", tool: "echo" } });
  expect(step.app?.takeAutomaticStart()).toBe(false);
  expect(segments([step, { ...step, call: "another", app: undefined }]).map(s => s.kind)).toEqual(["work", "app", "work"]);
});

it("consumes only the core's automatic start once and retires the handle on resume", () => {
  const { fake, conversation, id, send } = played({}, "codex");
  send(M1, "show");
  fake.startTurn(id);
  const call = fake.startTool(id, "mcp__chord__present_app", {}, { kind: "mcp" });
  fake.finishTool(id, call, "Ready");
  const event = { type: "mcpApp", call, token: "view", server: "chord", tool: "present_app", autoOpen: true } as const;
  conversation.apply(event);
  expect(conversation.call(call)?.app?.takeAutomaticStart()).toBe(true);
  conversation.apply(event);
  expect(conversation.call(call)?.app?.takeAutomaticStart()).toBe(false);
  conversation.resumed();
  expect(conversation.call(call)?.app?.token).toBeNull();
});

it.each([
  ["The user denied this tool.", true],
  ["MCP app ready. Open the tool step to use it.", false],
  ["MCP app ready in the conversation.", false],
] as const)("shows only successful past presentations for %s", (output, error) => {
  const c = new Conversation();
  c.lay({ cut: false, items: [
    { at: 1, event: { type: "toolStarted", parent: null, call: "p", kind: "mcp", name: "mcp__chord__present_app" } },
    { at: 2, event: { type: "toolFinished", parent: null, call: "p", output, error, changes: [], truncated: false } },
  ] }, null);
  render(Parts, { parts: [c.call("p")!], root: null });
  if (error) expect(screen.queryByTestId("mcp-app")).toBeNull();
  else expect(screen.getByTestId("mcp-app").textContent?.trim()).toBe("This app is no longer running.");
});

it("retires presentations heard before the reload snapshot", () => {
  const { fake, conversation, id, send } = played({}, "codex");
  send(M1, "show");
  fake.startTurn(id);
  const call = fake.startTool(id, "mcp__chord__present_app", {}, { kind: "mcp" });
  fake.finishTool(id, call, "Ready");
  conversation.apply({ type: "mcpApp", call, token: "view", server: "chord", autoOpen: true });
  conversation.restore(fake.snapshot(id));
  expect(conversation.call(call)?.app?.takeAutomaticStart()).toBe(false);
});

it("draws old presentations as text even when the transcript includes a handle", () => {
  const conversation = new Conversation();
  const call = "past";
  conversation.lay({ cut: false, items: [
    { at: 1, event: { type: "toolStarted", parent: null, call, kind: "mcp", name: "mcp__chord__present_app" } },
    { at: 2, event: { type: "toolFinished", parent: null, call, output: "Ready", error: false, changes: [], truncated: false } },
    { at: 3, event: { type: "mcpApp", call, token: "view", server: "chord", autoOpen: true } },
  ] }, null);
  const step = conversation.call(call)!;
  expect(step.app?.token).toBeNull();
  expect(step.app?.takeAutomaticStart()).toBe(false);
  render(Parts, { parts: [step], root: null });
  expect(screen.getByTestId("mcp-app")).toHaveTextContent("This app is no longer running.");
  expect(screen.queryByTestId("app-open")).toBeNull();
});


describe("late message confirmation", () => {
  it.each([false, true])("reconciles live and reload receipts after put-back=%s", (putBack) => {
    const { fake, conversation, id, send } = played();
    send(M1, "late words");
    fake.drop(id, M1, "Not confirmed by the agent. It may still arrive.");
    if (putBack) {
      conversation.forget(M1);
      send(M2, "late words");
    }
    const receipt = { type: "message" as const, message: M1, state: "taken" as const, text: "late words", images: [], error: null };
    conversation.apply(receipt);
    expect(conversation.messages[M1]).toMatchObject({ state: "taken", error: null, text: "late words" });
    if (putBack) expect(conversation.messages[M2].state).toBe("sent");
    // A window that attaches later reads it from the transcript, once.
    const reload = new Conversation();
    reload.restore({ ...fake.snapshot(id), messages: [receipt] });
    expect(reload.messages[M1]).toBeUndefined();
    expect(reload.entries).toEqual([]);
    const shown = new Conversation();
    shown.apply({ ...receipt, state: "dropped", error: "Not confirmed by the agent. It may still arrive." });
    shown.restore({ ...fake.snapshot(id), messages: [receipt] });
    expect(shown.messages[M1]).toMatchObject({ state: "taken", error: null, text: "late words" });
    expect(shown.entries.filter((entry) => entry.kind === "user")).toHaveLength(1);
    expect(reload.entries.filter((entry) => entry.kind === "note")).toEqual([]);
  });
});

it("keeps the author and computer through live events and snapshot restore", () => {
  const conversation = new Conversation();
  const event = { type: "message" as const, message: M1, state: "queued" as const, error: null, text: "same words", images: [], sender: { kind: "plugin" as const, name: "Calendar" }, by: { client: "desk", label: "Desk" } };
  conversation.apply(event);
  expect(conversation.messages[M1].sender).toEqual(event.sender);
  const restored = new Conversation();
  const fake = fakeIntegrated();
  fake.start({ agent: "claude-code", project: "/repo" });
  const id = "int-1";
  // Use the fixture snapshot's full shape, replacing only waiting messages.
  restored.restore({ ...fake.snapshot(id), messages: [event] });
  expect(restored.messages[M1].sender).toEqual(event.sender);
  expect(restored.messages[M1].by).toEqual(event.by);
});

it("keeps the host's effective policy separate from the native mode across configuration", () => {
  const conversation = new Conversation();
  const policy = { selected: "auto", effective: "acceptEdits", readsOnly: false, parentStanding: 3 } as const;
  conversation.apply({ type: "conversationPolicy", policy });
  conversation.apply({ type: "configured", mode: "native", model: null, effort: null, efforts: [] });
  expect(conversation.settings.policy).toEqual(policy);
  expect(conversation.settings.mode).toBe("native");
});

it("joins decisions on either side of the tool start without marking it finished", () => {
  const conversation = new Conversation();
  const decision = { mode: "auto", outcome: "allowed", rule: "write", targets: ["retry.ts"], elapsedMs: 2 } as const;
  const event = { type: "permissionDecision" as const, call: "edit", modeLabel: "Auto", decision: { ...decision, targets: [...decision.targets] } };
  conversation.apply(event);
  conversation.apply({ type: "toolStarted", call: "edit", name: "Edit", kind: "edit", parent: null });
  conversation.apply(event);
  expect(conversation.call("edit")?.decisions).toHaveLength(2);
  expect(conversation.call("edit")?.done).toBe(false);
});

describe("a call whose command is being checked", () => {
  function checking() {
    const conversation = new Conversation();
    conversation.apply({ type: "turnStarted", messages: [] });
    conversation.apply({ type: "toolStarted", call: "run", name: "Bash", kind: "command", parent: null });
    conversation.apply({ type: "permissionChecking", call: "run" });
    expect(conversation.call("run")?.checking).toBe(true);
    return conversation;
  }

  it.each([
    ["the decision", { type: "permissionDecision", call: "run", modeLabel: "Auto", decision: { mode: "auto", outcome: "allowed", rule: "unknown", targets: [], elapsedMs: 640 } }],
    ["a review given up", { type: "permissionChecked", call: "run" }],
    ["the card", { type: "permissionAsked", request: "r", call: "run", parent: null, tool: "Bash", input: { command: "make" }, truncated: false, description: null, path: null, readsOnly: false, choices: [] }],
    ["the call's end", { type: "toolFinished", call: "run", parent: null, error: true, output: "", truncated: false, changes: [] }],
    ["the turn's end", { type: "turnEnded", outcome: "interrupted", error: null, totalCostUsd: null, durationMs: null, usage: null }],
  ] as [string, Parameters<Conversation["apply"]>[0]][])("stops saying so at %s", (_, event) => {
    const conversation = checking();
    conversation.apply(event);
    expect(conversation.call("run")?.checking).toBe(false);
  });

  it("is not said of a call that finished", () => {
    const conversation = checking();
    conversation.apply({ type: "toolFinished", call: "run", parent: null, error: false, output: "", truncated: false, changes: [] });
    conversation.apply({ type: "permissionChecking", call: "run" });
    expect(conversation.call("run")?.checking).toBe(false);
  });
});

describe("a phone's message that waits on its machine", () => {
  const waiting = { type: "message" as const, message: M1, state: "queued" as const, error: null, text: "go on", images: [], waits: "account" as const };

  it("says so until the agent is given it", () => {
    const conversation = new Conversation(() => 1_000);
    conversation.apply(waiting);
    expect(conversation.messages[M1]).toMatchObject({ state: "queued", waits: "account" });
    expect(waitsForTurn(conversation.messages[M1])).toBe(false);
    conversation.apply({ type: "message", message: M1, state: "sent", error: null, text: "go on", images: [] });
    expect(conversation.messages[M1].state).toBe("sent");
    expect(conversation.messages[M1].waits).toBeUndefined();
  });

  it("is not called unanswered as the run ends, since the machine keeps it", () => {
    const conversation = new Conversation(() => 1_000);
    conversation.apply(waiting);
    conversation.apply({ type: "ended", code: 0, clean: true });
    expect(conversation.messages[M1]).toMatchObject({ state: "queued", waits: "account" });
    expect(conversation.unanswered()).toEqual([]);
  });

  it("marks one shown as sent before, and gives up on one whose phone was removed", () => {
    const conversation = new Conversation(() => 1_000);
    conversation.apply({ type: "message", message: M1, state: "sent", error: null, text: "go on", images: [] });
    conversation.apply(waiting);
    expect(conversation.messages[M1].state).toBe("queued");
    conversation.apply({ type: "message", message: M1, state: "dropped", error: "the phone it came from was removed", text: "go on", images: [] });
    expect(conversation.messages[M1]).toMatchObject({ state: "dropped", error: "the phone it came from was removed" });
  });
});

function overlappingTurn(sameId: boolean, recordedAt = 10) {
  const { fake, id } = played();
  const thread = new Conversation(() => 500);
  thread.restore({ ...fake.snapshot(id), capturedAt: 9 });
  thread.sending("m1", "Hello there");
  thread.apply({ type: "message", message: "m1", state: "sent", error: null, text: null, images: [] }, 10);
  thread.apply({ type: "turnStarted", messages: ["m1"] }, 11);
  thread.apply({ type: "text", block: "b1", text: "Reply", parent: null, done: true }, 12);
  const message = sameId ? "m1" : "step-1";
  const block = sameId ? "b1" : "step-2";
  thread.lay({ cut: false, items: [
    { at: 1, event: { type: "text", block: "old", text: "Old", parent: null, done: true } },
    { at: recordedAt, event: { type: "message", message, state: "sent", error: null, text: "Hello there", images: [] } },
    { at: recordedAt + 1, event: { type: "turnStarted", messages: [message] } },
    { at: recordedAt + 2, event: { type: "text", block, text: "Reply", parent: null, done: true } },
  ] }, { at: 0, since: null });
  return thread.entries.map(entry => {
    if (entry.kind === "user") return thread.messages[entry.message].text;
    if (entry.kind === "agent") return entry.parts.map(part => part.kind === "text" ? part.text : part.kind).join("|");
    return entry.kind;
  });
}

it("lays a live turn once when history uses its message and block ids", () => {
  expect(overlappingTurn(true)).toEqual(["Old", "Hello there", "Reply"]);
});

it("lays a live turn once when Antigravity assigns its own step ids", () => {
  expect(overlappingTurn(false)).toEqual(["Old", "Hello there", "Reply"]);
});

it("keeps an identical exchange recorded before the snapshot on the host clock", () => {
  expect(overlappingTurn(false, 3)).toEqual(["Old", "Hello there", "Reply", "Hello there", "Reply"]);
});
