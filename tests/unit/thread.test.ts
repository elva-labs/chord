import { createRawSnippet } from "svelte";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Conversation, type Command, type Part, type TextPart, type ToolCall } from "$lib/conversation.svelte";
import type { IntegratedEventBody, IntegratedToolKind, PermissionOffer } from "$lib/core";
import { REPORTS_HEAD } from "$lib/instructions";
import {
  fileChangeIn,
  stillThere,
  asks,
  clock,
  commandEnd,
  dayName,
  foldKey,
  held,
  locate,
  notRead,
  timeBreaks,
  choiceLabel,
  choiceMeans,
  choiceMeansIn,
  inputPath,
  lastRun,
  lineCount,
  mcpName,
  nameSessionsBy,
  requestPaths,
  revealed,
  place,
  placeResults,
  phraseText,
  replyMarkdown,
  secretsNamed,
  address,
  drawnPart,
  nowDoing,
  runningCall,
  segments,
  shortPath,
  span,
  speaker,
  startedIds,
  stepInput,
  stepTitle,
  tokens,
  toHear,
  workSummary,
} from "$lib/thread";

function call(over: Partial<ToolCall> = {}): ToolCall {
  return {
    kind: "tool",
    call: `c${Math.random()}`,
    parent: null,
    name: "Bash",
    tool: "command",
    input: { command: "npm test" },
    inputText: "",
    inputDone: true,
    inputTruncated: false,
    output: "",
    gap: false,
    done: true,
    error: false,
    result: "",
    truncated: false,
    changes: [],
    parts: [],
    tasks: [],
    answer: null,
    withdrawn: false,
    plan: false,
    at: 0,
    until: 1000,
    ...over,
  };
}

function text(over: Partial<TextPart> = {}): TextPart {
  return {
    kind: "text",
    block: `b${Math.random()}`,
    text: "hello",
    done: true,
    gap: false,
    at: 0,
    until: 0,
    ...over,
  };
}

const change = (path: string) => ({
  path,
  kind: "update" as const,
  to: null,
  hunks: [],
  content: null,
  truncated: false,
});

describe("how a run is drawn", () => {
  it("folds each stretch of work between two things said into one", () => {
    const parts: Part[] = [
      call({ call: "1" }),
      text({ kind: "thinking", block: "t" }),
      text({ block: "a" }),
      call({ call: "2" }),
      text({ block: "b" }),
    ];
    expect(segments(parts).map((segment) => [segment.kind, segment.kind === "work" ? segment.parts.length : 1])).toEqual([
      ["work", 2],
      ["text", 1],
      ["work", 1],
      ["text", 1],
    ]);
  });

  it("keeps an open question out of the thread, for the dock, and a settled one in", () => {
    const question = (outcome: "open" | "answered") => ({
      kind: "question" as const,
      key: outcome,
      request: outcome,
      questions: [],
      answers: null,
      outcome,
      at: 0,
      until: 0,
    });
    expect(segments([question("open")])).toEqual([]);
    expect(segments([question("answered")]).map((segment) => segment.kind)).toEqual(["question"]);
  });
});

describe("the line a stretch of work folds into", () => {
  it("says how long it took and what came of it", () => {
    const summary = workSummary(
      [
        call({ tool: "read", name: "Read", at: 0, until: 2000 }),
        call({ tool: "read", name: "Read" }),
        call({ tool: "search", name: "Grep" }),
        call({ tool: "edit", name: "Edit", changes: [change("/a"), change("/b")] }),
        call({ tool: "edit", name: "Write", input: { file_path: "/a" } }),
        call({ tool: "command" }),
        call({ tool: "command", error: true }),
        call({ tool: "agent", name: "Task" }),
        call({ tool: "web", name: "WebFetch" }),
        call({ tool: "mcp", name: "mcp__chord__start", result: "Started session s-1 in x." }),
        call({ tool: "mcp", name: "mcp__github__issues" }),
        call({ tool: "other", name: "TodoWrite", plan: true }),
      ],
      0,
    );
    expect(summary).toEqual({
      running: false,
      waiting: false,
      head: "Worked for 2s",
      detail:
        "changed 2 files, ran 2 commands, read 2 files, searched once, looked on the web once, started 1 subagent, started 1 session, used 1 tool, 1 failed",
      files: ["/a", "/b"],
    });
  });

  it("counts the time so far while the work goes on", () => {
    expect(workSummary([call({ at: 1000, done: false })], 181_000)).toMatchObject({
      running: true,
      head: "Working for 3m",
    });
  });

  it("stands still while the agent waits for the user, and leaves the wait out after", () => {
    const parts = [call({ at: 0, done: false })];
    const said = (now: number, until?: number) => workSummary(parts, now, false, [{ at: 60_000, until }]);
    expect(said(90_000)).toMatchObject({ running: true, waiting: true, head: "Working for 1m" });
    expect(said(600_000).head).toBe("Working for 1m");
    // Answered after nine minutes, it counts on from where it stood.
    expect(said(660_000, 600_000)).toMatchObject({ waiting: false, head: "Working for 2m" });
    // Two asked at once are one wait, and one before the work none of it.
    const waits = [{ at: 60_000, until: 180_000 }, { at: 120_000, until: 240_000 }, { at: -50_000, until: -10_000 }];
    expect(workSummary(parts, 300_000, false, waits).head).toBe("Working for 2m");
  });

  it("takes a wait it did not hear begin only from the stretch that ran when the window joined", () => {
    const MIN = 60_000;
    const over = [call({ at: 0, until: MIN }), call({ at: MIN, until: 11 * MIN })];
    const running = [call({ at: 12 * MIN, until: 13 * MIN }), call({ at: 13 * MIN, done: false })];
    const open = [{ at: null, joined: 20 * MIN }];
    const answered = [{ at: null, joined: 20 * MIN, until: 25 * MIN }];
    for (const waits of [open, answered]) {
      expect(workSummary(over, 30 * MIN, false, waits).head).toBe("Worked for 11m");
      expect(workSummary([over[1]], 30 * MIN, false, waits).head).toBe("Worked for 10m");
    }
    expect(workSummary(running, 24 * MIN, false, open)).toMatchObject({ waiting: true, head: "Working for 1m" });
    expect(workSummary(running, 26 * MIN, false, answered).head).toBe("Working for 2m");
    // Steps after the answer, and the end of the stretch, leave the wait out still.
    const went = [running[0], call({ at: 13 * MIN, until: 27 * MIN }), call({ at: 27 * MIN, until: 28 * MIN })];
    expect(workSummary(went, 40 * MIN, false, answered).head).toBe("Worked for 4m");
    // Work begun after the answer has no part in it.
    expect(workSummary([call({ at: 26 * MIN, until: 29 * MIN })], 40 * MIN, false, answered).head).toBe("Worked for 3m");
  });

  it("says a stretch of thinking alone is thought", () => {
    expect(workSummary([text({ kind: "thinking", at: 0, until: 5000 })], 0).head).toBe("Thought for 5s");
    expect(workSummary([text({ kind: "thinking", done: false })], 0).head).toBe("Thinking");
  });

  it("does not count a call the user denied as failed", () => {
    expect(
      workSummary([call({ error: true, answer: { choice: "deny", message: null } })], 0).detail,
    ).toBe("ran 1 command");
  });
});

describe("a span of time", () => {
  it("is said in the largest unit that reads", () => {
    expect(span(0)).toBe("1s");
    expect(span(12_400)).toBe("12s");
    expect(span(3 * 60_000 + 10_000)).toBe("3m");
    expect(span(65 * 60_000)).toBe("1h 5m");
    expect(span(120 * 60_000)).toBe("2h");
  });
});

describe("a step's title", () => {
  it("says what it does while it runs and what it did once done", () => {
    expect(stepTitle(call({ done: false }))).toEqual({ lead: ["Running"], object: "npm test" });
    expect(stepTitle(call())).toEqual({ lead: ["Ran"], object: "npm test" });
    expect(stepTitle(call({ input: { command: "a\nb" } })).object).toBe("a …");
    expect(stepTitle(call({ tool: "read", name: "Read", input: { file_path: "/repo/src/a.ts" } }), "/repo")).toEqual({
      lead: ["Read"],
      object: "src/a.ts",
    });
    expect(stepTitle(call({ tool: "edit", name: "anything", input: { file_path: "/x/y", content: "z" } })).lead).toEqual(["Wrote"]);
    expect(
      stepTitle(call({ tool: "edit", name: "anything", input: { file_path: "/x/y" }, changes: [{ path: "/x/y", kind: "create", to: null, hunks: [], content: "z", truncated: false }] })).lead,
    ).toEqual(["Wrote"]);
    expect(stepTitle(call({ tool: "edit", name: "Write", input: { file_path: "/x/y" } })).lead).toEqual(["Edited"]);
    expect(stepTitle(call({ tool: "search", name: "Grep", input: { pattern: "foo" } }))).toEqual({
      lead: ["Searched for"],
      object: "foo",
    });
    expect(stepTitle(call({ tool: "web", name: "WebFetch", input: { url: "https://a.b" } })).lead).toEqual(["Fetched"]);
    expect(stepTitle(call({ tool: "web", name: "WebSearch", input: { query: "q" } })).lead).toEqual(["Searched the web for"]);
    expect(stepTitle(call({ tool: "agent", name: "Task", input: { description: "Explore" } }))).toEqual({
      lead: ["A subagent worked on"],
      object: "Explore",
    });
    // A subagent whose work is a conversation of its own was started by the call.
    expect(stepTitle(call({ tool: "agent", name: "spawnAgent", input: { prompt: "Map it\nquietly" } }), null, true)).toEqual({
      lead: ["Started a subagent for"],
      object: "Map it …",
      quoted: true,
    });
    expect(stepTitle(call({ tool: "subagents", name: "wait", input: { act: "wait", subagents: ["a", "b"] } }))).toEqual({
      lead: ["Waited on 2 subagents"],
      object: null,
    });
    expect(stepTitle(call({ tool: "subagents", name: "wait", done: false, input: { act: "wait", subagents: ["a"] } })).lead).toEqual([
      "Waiting on a subagent",
    ]);
    expect(stepTitle(call({ tool: "subagents", name: "sendInput", input: { act: "message", subagents: ["a"] } })).lead).toEqual([
      "Sent a message to a subagent",
    ]);
    expect(stepTitle(call({ tool: "subagents", name: "closeAgent", input: { act: "stop", subagents: ["a"] } })).lead).toEqual([
      "Stopped a subagent",
    ]);
    expect(stepTitle(call({ tool: "subagents", name: "followupTask", input: { act: "followup", subagents: ["a"] } })).lead).toEqual([
      "Gave a subagent a follow-up task",
    ]);
    expect(
      stepTitle(call({ tool: "subagents", name: "followupTask", done: false, input: { act: "followup", subagents: ["a", "b"] } })).lead,
    ).toEqual(["Giving 2 subagents a follow-up task"]);
    expect(stepTitle(call({ tool: "subagents", name: "interruptAgent", input: { act: "interrupt", subagents: ["a"] } })).lead).toEqual([
      "Interrupted a subagent",
    ]);
    expect(stepTitle(call({ tool: "subagents", name: "listAgents", input: { act: "list", subagents: [] } })).lead).toEqual([
      "Listed subagents",
    ]);
    expect(stepTitle(call({ tool: "subagents", name: "sendMessage", done: false, input: { act: "message", subagents: ["a"] } })).lead).toEqual([
      "Sending a message to a subagent",
    ]);
    expect(stepTitle(call({ tool: "mcp", name: "mcp__github__list_issues" }))).toEqual({
      lead: ["Used ", { name: "github" }, "'s"],
      object: "list_issues",
    });
    expect(stepTitle(call({ tool: "other", name: "anything", plan: true })).lead).toEqual(["Updated the plan"]);
    expect(stepTitle(call({ tool: "other", name: "TodoWrite" })).lead).toEqual(["Used"]);
    expect(stepTitle(call({ tool: "other", name: "Skill" }))).toEqual({ lead: ["Used"], object: "Skill" });
  });

  it("reads what has come of an input that is still streaming", () => {
    expect(
      stepTitle(
        call({ done: false, inputDone: false, input: null, inputText: '{"command":"cargo te' }),
      ),
    ).toEqual({ lead: ["Running"], object: null });
    expect(
      stepTitle(
        call({ done: false, inputDone: false, input: null, inputText: '{"command":"cargo test","timeout":' }),
      ),
    ).toEqual({ lead: ["Running"], object: "cargo test" });
  });
});

describe("Chord's wait and notify in a run", () => {
  const WAIT = "mcp__chord__wait";
  const NOTIFY = "mcp__chord__notify";
  const shape = (parts: Part[]) =>
    segments(parts).map((segment) =>
      segment.kind === "work" ? `work:${segment.parts.map((part) => (part.kind === "tool" ? part.name : part.kind)).join("+")}` : segment.kind,
    );
  const running = () => {
    const c = new Conversation(() => 0);
    c.apply({ type: "turnStarted", messages: [] });
    return c;
  };

  it("are not drawn, while every other call is, Chord's others included", () => {
    expect(drawnPart(call({ name: WAIT, tool: "mcp" }))).toBe(false);
    expect(drawnPart(call({ name: NOTIFY, tool: "mcp" }))).toBe(false);
    expect(drawnPart(call({ name: "mcp__chord__note", tool: "mcp" }))).toBe(false);
    expect(drawnPart(call({ name: "mcp__chord__notes", tool: "mcp" }))).toBe(false);
    expect(drawnPart(call({ name: "mcp__chord__send", tool: "mcp" }))).toBe(true);
    expect(drawnPart(call({ name: "mcp__other__wait", tool: "mcp" }))).toBe(true);
    // A transcript written before the rename names the server the old way.
    expect(drawnPart(call({ name: "mcp__agent-workbench__wait", tool: "mcp" }))).toBe(false);
    expect(drawnPart(call())).toBe(true);
    expect(drawnPart(text())).toBe(true);
  });

  it("leave a message followed only by them the last thing in its run, while the wait runs and after", () => {
    const answer = text({ text: "The cache races on its clock." });
    const waiting: Part[] = [answer, call({ name: WAIT, tool: "mcp", done: false })];
    expect(shape(waiting)).toEqual(["text"]);
    expect(runningCall(waiting)).toBeNull();
    // A turn that is only waiting says on what, with no step of its own.
    expect(nowDoing(running(), waiting)).toBe("Waiting on the sessions it started");
    const onOne: Part[] = [answer, call({ name: WAIT, tool: "mcp", done: false, input: { session: "s-9" } })];
    expect(nowDoing(running(), onOne)).toBe("Waiting on a session");
    // A note on the row only flashes past, and says nothing of its own.
    expect(nowDoing(running(), [answer, call({ name: NOTIFY, tool: "mcp", done: false })])).toBe("Working");
    const done: Part[] = [answer, call({ name: WAIT, tool: "mcp" }), call({ name: NOTIFY, tool: "mcp" }), call({ name: WAIT, tool: "mcp" })];
    expect(shape(done)).toEqual(["text"]);
  });

  it("leave a message followed by any mix of wait, notify, name, note and notes in full", () => {
    const answer = text({ text: "The whole answer." });
    const mixed: Part[] = ["note", "notify", "name", "notes", "wait"].map((tool) => call({ name: `mcp__chord__${tool}`, tool: "mcp" }));
    expect(shape([answer, ...mixed])).toEqual(["text"]);
    expect(shape([answer, call({ name: "mcp__chord__note", tool: "mcp" }), call({ name: WAIT, tool: "mcp", done: false })])).toEqual(["text"]);
  });

  it("keep the last message of a stretch whole after real calls, wherever it sits in the turn", () => {
    const start = call({ name: "mcp__chord__start", tool: "mcp", call: "start" });
    const parts: Part[] = [
      call({ name: "Bash", call: "one" }),
      start,
      text({ block: "long", text: "A long answer." }),
      call({ name: WAIT, tool: "mcp" }),
      call({ name: "mcp__chord__notes", tool: "mcp" }),
    ];
    expect(shape(parts)).toEqual(["work:Bash+mcp__chord__start", "text"]);
  });

  it("keep the text before each wait of a turn the user wrote into", () => {
    const c = new Conversation(() => 0);
    const events: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "go", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "toolStarted", call: "s-1", parent: null, name: "mcp__chord__start", kind: "mcp" },
      { type: "toolFinished", call: "s-1", parent: null, output: "Started s-2.", error: false, truncated: false, changes: [] },
      { type: "text", block: "b-1", parent: null, text: "First answer.", done: true },
      { type: "toolStarted", call: "w-1", parent: null, name: WAIT, kind: "mcp" },
      { type: "message", message: "m-2", state: "taken", error: null, text: "and?", images: [] },
      { type: "toolFinished", call: "w-1", parent: null, output: "", error: false, truncated: false, changes: [] },
      { type: "text", block: "b-2", parent: null, text: "Second answer.", done: true },
      { type: "toolStarted", call: "w-2", parent: null, name: WAIT, kind: "mcp" },
    ];
    for (const event of events) c.apply(event);
    const shown = c.entries.flatMap((entry) => (entry.kind === "agent" ? segments(entry.parts) : []));
    const texts = shown.flatMap((segment) => (segment.kind === "text" ? [segment.part.text] : []));
    expect(texts).toEqual(["First answer.", "Second answer."]);
  });

  it("show a long answer written while the user sends another message, after calls in a turn that went on", () => {
    const c = new Conversation(() => 0);
    const tool = (id: string, name: string, kind: "command" | "mcp") =>
      [
        { type: "toolStarted", call: id, parent: null, name, kind },
        { type: "toolFinished", call: id, parent: null, output: "ok", error: false, truncated: false, changes: [] },
      ] as IntegratedEventBody[];
    const events: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "go", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "toolStarted", call: "w-1", parent: null, name: WAIT, kind: "mcp" },
      { type: "message", message: "m-2", state: "taken", error: null, text: "also", images: [] },
      { type: "toolFinished", call: "w-1", parent: null, output: "", error: false, truncated: false, changes: [] },
      ...tool("b-1", "Bash", "command"),
      { type: "text", block: "short", parent: null, text: "Short.", done: true },
      ...tool("b-2", "Bash", "command"),
      { type: "text", block: "long", parent: null, text: "The long ", done: false },
      { type: "message", message: "m-3", state: "queued", error: null, text: "more", images: [] },
      { type: "text", block: "long", parent: null, text: "answer.", done: false },
      { type: "text", block: "long", parent: null, text: "The long answer.", done: true },
      { type: "toolStarted", call: "w-2", parent: null, name: WAIT, kind: "mcp" },
      { type: "message", message: "m-3", state: "taken", error: null, text: "more", images: [] },
    ];
    for (const event of events) c.apply(event);
    const texts = c.entries.flatMap((entry) => (entry.kind === "agent" ? segments(entry.parts) : [])).flatMap((segment) => (segment.kind === "text" ? [segment.part.text] : []));
    expect(texts).toEqual(["Short.", "The long answer."]);
  });

  it("show the text after a taken message in a history read, as the transcript's events come", () => {
    const c = new Conversation(() => 0);
    const wait = (id: string): IntegratedEventBody[] => [
      { type: "toolStarted", call: id, parent: null, name: WAIT, kind: "mcp" },
      { type: "toolFinished", call: id, parent: null, output: "", error: false, truncated: false, changes: [] },
    ];
    const items: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "go", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "text", block: "t#1", parent: null, text: "First.", done: true },
      ...wait("w-1"),
      { type: "message", message: "m-2", state: "taken", error: null, text: "also", images: [] },
      { type: "toolStarted", call: "s-1", parent: null, name: "mcp__chord__start", kind: "mcp" },
      { type: "toolFinished", call: "s-1", parent: null, output: "Started s-2.", error: false, truncated: false, changes: [] },
      { type: "thinking", block: "u#0", parent: null, text: "hmm", done: true },
      ...wait("w-2"),
      { type: "message", message: "m-3", state: "taken", error: null, text: "more", images: [] },
      { type: "text", block: "v#1", parent: null, text: "The long answer.", done: true },
      { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null },
    ];
    c.lay({ items: items.map((event, at) => ({ at: at + 1, event })), cut: false }, null);
    const texts = c.entries.flatMap((entry) => (entry.kind === "agent" ? segments(entry.parts) : [])).flatMap((segment) => (segment.kind === "text" ? [segment.part.text] : []));
    expect(texts).toEqual(["First.", "The long answer."]);
  });

  it("do not join the work before and after a message, nor count in it", () => {
    const parts: Part[] = [
      text({ block: "a" }),
      call({ name: "Bash", call: "real" }),
      call({ name: WAIT, tool: "mcp" }),
      text({ block: "b" }),
      call({ name: WAIT, tool: "mcp", done: false }),
    ];
    expect(shape(parts)).toEqual(["text", "work:Bash", "text"]);
    const work = segments(parts)[1];
    expect(work.kind === "work" && workSummary(work.parts, 0).detail).toBe("ran 1 command");
    expect(nowDoing(running(), parts)).toBe("Waiting on the sessions it started");
  });

  it("leave thinking they follow in sight, whatever the run does next, and no other", () => {
    const thought = (words = "Yes: the cache is fixed.") => text({ kind: "thinking", text: words });
    const wait = (done = true) => call({ name: WAIT, tool: "mcp", done });
    const notify = () => call({ name: NOTIFY, tool: "mcp" });
    expect(shape([call({ name: "Bash" }), thought(), notify(), wait(false)])).toEqual(["work:Bash", "thought"]);
    expect(shape([thought(), wait()])).toEqual(["thought"]);
    // Words before it do not hide it, nor a closing line after the call.
    expect(shape([text({ text: "Looking." }), thought(), wait()])).toEqual(["text", "thought"]);
    expect(shape([thought(), notify(), text({ text: "Yes." })])).toEqual(["thought", "text"]);
    // Empty thinking, unfinished thinking, work or words right after it: the thinking stays work.
    expect(shape([thought(" "), wait()])).toEqual(["work:thinking"]);
    expect(shape([text({ kind: "thinking", done: false }), wait(false)])).toEqual(["work:thinking"]);
    expect(shape([thought(), call({ name: "Bash" }), wait()])).toEqual(["work:thinking+Bash"]);
    expect(shape([thought(), text({ text: "Yes." }), notify()])).toEqual(["work:thinking", "text"]);
    expect(shape([thought()])).toEqual(["work:thinking"]);
    // Work after the calls, with or without words after it: the thinking stays in sight.
    const noted = () => call({ name: "mcp__chord__note", tool: "mcp" });
    expect(shape([thought(), noted(), call({ name: "Bash" })])).toEqual(["thought", "work:Bash"]);
    expect(shape([thought(), noted(), call({ name: "Bash" }), text({ text: "Done." })])).toEqual(["thought", "work:Bash", "text"]);
    expect(shape([thought(), noted(), notify(), text({ text: "Yes." })])).toEqual(["thought", "text"]);
    // Each one: what it said at an earlier wait stays in sight too.
    expect(shape([thought(), wait(), thought("Still waiting."), wait(false)])).toEqual(["thought", "thought"]);
    const note = call({ name: "mcp__chord__note", tool: "mcp" });
    const shown = segments([thought("A"), note, thought("B"), wait(false)]).flatMap((segment) => (segment.kind === "thought" ? [segment.part.text] : []));
    expect(shown).toEqual(["A", "B"]);
  });

  it("leave what a run that is over said last under its closing work when no words follow it", () => {
    const over = (parts: Part[]) =>
      segments(parts, true).map((segment) =>
        segment.kind === "work"
          ? `work:${segment.parts.map((part) => (part.kind === "tool" ? part.name : part.kind)).join("+")}`
          : segment.kind === "thought"
            ? `thought:${segment.part.text}`
            : segment.kind,
      );
    const thought = (words: string) => text({ kind: "thinking", text: words });
    const empty = () => text({ kind: "thinking", text: "" });
    const bash = () => call({ name: "Bash" });
    // A message sent mid-turn starts the run; the answer is thought, then a command.
    expect(over([empty(), thought("Yes, it persists."), bash()])).toEqual(["work:thinking+Bash", "thought:Yes, it persists."]);
    expect(over([bash(), thought("Done."), bash(), empty(), call({ name: WAIT, tool: "mcp" })])).toEqual([
      "work:Bash+Bash+thinking",
      "thought:Done.",
    ]);
    // Only the last thing said; earlier thinking stays work.
    expect(over([thought("A"), bash(), thought("B"), bash()])).toEqual(["work:thinking+Bash+Bash", "thought:B"]);
    // Words after the thinking, or the last thing said being words: nothing moves.
    expect(over([thought("A"), text({ text: "Yes." }), bash()])).toEqual(["work:thinking", "text", "work:Bash"]);
    expect(over([text({ text: "Yes." }), bash()])).toEqual(["text", "work:Bash"]);
    // No work after it, or unfinished: it stays where it is.
    expect(over([thought("A")])).toEqual(["work:thinking"]);
    expect(over([text({ kind: "thinking", text: "A", done: false }), bash()])).toEqual(["work:thinking+Bash"]);
    // Thinking before a wait or note is already in sight where it stands.
    const note = call({ name: "mcp__chord__note", tool: "mcp" });
    expect(over([thought("A"), note, bash()])).toEqual(["thought:A", "work:Bash"]);
    // While the run goes on, the thinking stays folded.
    expect(shape([empty(), thought("Yes, it persists."), bash()])).toEqual(["work:thinking+thinking+Bash"]);
  });

  it("keep a work line's key once what the run said last moves out from under it", () => {
    const keys = (parts: Part[], over: boolean) =>
      segments(parts, over).flatMap((segment) => (segment.kind === "work" ? [segment.key] : []));
    const said = text({ kind: "thinking", block: "t-1", text: "Yes, it persists." });
    const bash = call({ call: "c-1", name: "Bash" });
    expect(keys([said, bash], false)).toEqual(["work:t-1"]);
    expect(keys([said, bash], true)).toEqual(["work:t-1"]);
    // A line that started before the thinking keeps the key it started with.
    const first = call({ call: "c-0", name: "Bash" });
    expect(keys([first, said, bash], false)).toEqual(["work:c-0"]);
    expect(keys([first, said, bash], true)).toEqual(["work:c-0"]);
  });

  it("leave thinking in sight when empty thinking stands between it and them, in either order", () => {
    const thought = text({ kind: "thinking", block: "m#1", text: "Yes: the cache is fixed." });
    const empty = text({ kind: "thinking", block: "m#0", text: "" });
    const wait = call({ name: WAIT, tool: "mcp", done: false });
    expect(shape([empty, thought, wait])).toEqual(["work:thinking", "thought"]);
    expect(shape([thought, empty, wait])).toEqual(["thought", "work:thinking"]);
    expect(shape([thought, wait, empty, call({ name: "Bash" })])).toEqual(["thought", "work:thinking+Bash"]);
  });

  it("leave what it thought before each wait or note in sight when the turn goes on in work, live and read back", () => {
    const tool = (id: string, name: string, kind: IntegratedToolKind, done = true): IntegratedEventBody[] => [
      { type: "toolStarted", call: id, parent: null, name, kind },
      ...(done ? [{ type: "toolFinished", call: id, parent: null, output: "", error: false, truncated: false, changes: [] } as IntegratedEventBody] : []),
    ];
    const events: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "go", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      ...tool("c-1", "Bash", "command"),
      ...tool("c-2", "mcp__chord__start", "mcp"),
      { type: "thinking", block: "t-1", parent: null, text: "Both reviews are started.", done: true },
      ...tool("w-1", WAIT, "mcp"),
      ...tool("c-3", "Read", "read"),
      ...tool("n-1", "mcp__chord__note", "mcp"),
      ...tool("n-2", "mcp__chord__note", "mcp"),
      { type: "thinking", block: "t-2", parent: null, text: "The first is in; waiting on the second.", done: true },
      ...tool("w-2", WAIT, "mcp"),
      ...tool("c-4", "Bash", "command"),
      { type: "text", block: "b-1", parent: null, text: "Both are in.", done: true },
      { type: "thinking", block: "t-3", parent: null, text: "Now the docs.", done: true },
      ...tool("w-3", WAIT, "mcp"),
      ...tool("w-4", WAIT, "mcp"),
      { type: "text", block: "b-2", parent: null, text: "Still waiting.", done: true },
      ...tool("c-5", "mcp__chord__sessions", "mcp"),
      ...tool("w-5", WAIT, "mcp", false),
    ];
    const live = new Conversation(() => 0);
    for (const event of events) live.apply(event);
    const read = new Conversation(() => 0);
    read.lay({ items: events.map((event, at) => ({ at: at + 1, event })), cut: false }, null);
    for (const c of [live, read]) {
      const runs = c.entries.filter((entry) => entry.kind === "agent");
      expect(runs.map((entry) => (entry.kind === "agent" ? shape(entry.parts) : []))).toEqual([
        ["work:Bash+mcp__chord__start", "thought", "work:Read", "thought", "work:Bash", "text", "thought", "text", "work:mcp__chord__sessions"],
      ]);
      const found = held(c).filter((item) => item.markdown !== null && item.folds.length === 0);
      expect(found.map((item) => item.markdown)).toEqual([
        "Both reviews are started.",
        "The first is in; waiting on the second.",
        "Both are in.",
        "Now the docs.",
        "Still waiting.",
      ]);
    }
  });

  it("keeps a reply in place when its whole block identifies streamed thinking as text", () => {
    const conversation = new Conversation(() => 0);
    conversation.apply({ type: "turnStarted", messages: [] });
    conversation.apply({ type: "message", message: "question", state: "taken", error: null, text: "Did it build?", images: [] });
    const thought = { type: "thinking", block: "reply#1", parent: null, text: "Yes", done: false } as const;
    conversation.apply(thought);
    conversation.apply({ ...thought, type: "text", text: "Yes, it built.", done: true });
    conversation.apply({ ...thought, block: "next#0", text: "Consider the exit code.", done: true });
    conversation.apply({ ...thought, type: "text", block: "last", text: "Tests passed.", done: true });
    expect(held(conversation).filter((item) => item.markdown && !item.folds.length).map((item) => item.markdown))
      .toEqual(["Yes, it built.", "Tests passed."]);
  });

  it("leave an answer thought before a wait in sight after a message taken mid-turn, however its empty thinking comes", () => {
    const begun: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "go", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "toolStarted", call: "w-1", parent: null, name: WAIT, kind: "mcp" },
      { type: "message", message: "m-2", state: "taken", error: null, text: "Should the two lists be one?", images: [] },
      { type: "toolFinished", call: "w-1", parent: null, output: "", error: false, truncated: false, changes: [] },
    ];
    const empty: IntegratedEventBody = { type: "thinking", block: "m#0", parent: null, text: "", done: true };
    const answer: IntegratedEventBody[] = [
      { type: "thinking", block: "m#1", parent: null, text: "Yes, as one ", done: false },
      { type: "thinking", block: "m#1", parent: null, text: "list.", done: false },
      { type: "thinking", block: "m#1", parent: null, text: "Yes, as one list.", done: true },
    ];
    const wait: IntegratedEventBody = { type: "toolStarted", call: "w-2", parent: null, name: WAIT, kind: "mcp" };
    // The empty block told before the answer, after it, or, as a history read has it, not at all.
    for (const [events, drawn] of [
      [[...begun, empty, ...answer, wait], ["work:thinking", "thought"]],
      [[...begun, ...answer, empty, wait], ["thought", "work:thinking"]],
      [[...begun, ...answer, wait], ["thought"]],
    ] as const) {
      const live = new Conversation(() => 0);
      for (const event of events) live.apply(event);
      const read = new Conversation(() => 0);
      read.lay({ items: events.map((event, at) => ({ at: at + 1, event })), cut: false }, null);
      for (const c of [live, read]) {
        const runs = c.entries.filter((entry) => entry.kind === "agent");
        expect(runs.map((entry) => (entry.kind === "agent" ? shape(entry.parts) : []))).toEqual([[], drawn]);
        const found = held(c).filter((item) => item.markdown !== null && item.folds.length === 0);
        expect(found.map((item) => item.markdown)).toEqual(["Yes, as one list."]);
      }
    }
  });

  it("leave an answer said in thinking before notify in sight, in a turn the user's message began, live and read back", () => {
    const run = (closing: string | null): IntegratedEventBody[] => [
      { type: "message", message: "m-1", state: "sent", error: null, text: "Can you check?", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "thinking", block: "t-1", parent: null, text: "Look at the tests.", done: true },
      { type: "toolStarted", call: "c-1", parent: null, name: "Bash", kind: "command" },
      { type: "toolFinished", call: "c-1", parent: null, output: "", error: false, truncated: false, changes: [] },
      { type: "thinking", block: "t-2", parent: null, text: "Then the docs.", done: true },
      { type: "toolStarted", call: "c-2", parent: null, name: "Bash", kind: "command" },
      { type: "toolFinished", call: "c-2", parent: null, output: "", error: false, truncated: false, changes: [] },
      { type: "thinking", block: "t-3", parent: null, text: "Five things are wrong. Shall I fix them?", done: true },
      { type: "toolStarted", call: "n-1", parent: null, name: NOTIFY, kind: "mcp" },
      { type: "toolFinished", call: "n-1", parent: null, output: "", error: false, truncated: false, changes: [] },
      ...(closing === null ? [] : [{ type: "text", block: "b-1", parent: null, text: closing, done: true } as IntegratedEventBody]),
    ];
    // Ending on the thinking, with no text after the call, and with one closing line.
    for (const [closing, drawn] of [
      [null, ["work:thinking+Bash+thinking+Bash", "thought"]],
      ["Shall I make those five changes as one commit?", ["work:thinking+Bash+thinking+Bash", "thought", "text"]],
    ] as const) {
      const events = run(closing);
      const live = new Conversation(() => 0);
      for (const event of events) live.apply(event);
      const read = new Conversation(() => 0);
      read.lay({ items: events.map((event, at) => ({ at: at + 1, event })), cut: false }, null);
      for (const c of [live, read]) {
        const runs = c.entries.filter((entry) => entry.kind === "agent");
        expect(runs.map((entry) => (entry.kind === "agent" ? shape(entry.parts) : []))).toEqual([drawn]);
        const found = held(c).filter((item) => item.markdown !== null && item.folds.length === 0);
        expect(found.map((item) => item.markdown)).toEqual(
          closing === null ? ["Five things are wrong. Shall I fix them?"] : ["Five things are wrong. Shall I fix them?", closing],
        );
      }
    }
  });

  it("leave the thinking before the wait of each run in sight around a message taken mid-turn, live and read back", () => {
    const events: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "go", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "thinking", block: "t-1", parent: null, text: "Start the review.", done: true },
      { type: "toolStarted", call: "w-1", parent: null, name: WAIT, kind: "mcp" },
      { type: "message", message: "m-2", state: "taken", error: null, text: "Is the cache fixed?", images: [] },
      { type: "toolFinished", call: "w-1", parent: null, output: "", error: false, truncated: false, changes: [] },
      { type: "thinking", block: "t-2", parent: null, text: "Yes: the cache is fixed.", done: true },
      { type: "toolStarted", call: "w-2", parent: null, name: WAIT, kind: "mcp" },
    ];
    const live = new Conversation(() => 0);
    for (const event of events) live.apply(event);
    const read = new Conversation(() => 0);
    read.lay({ items: events.map((event, at) => ({ at: at + 1, event })), cut: false }, null);
    for (const c of [live, read]) {
      const runs = c.entries.filter((entry) => entry.kind === "agent");
      expect(runs.map((entry) => (entry.kind === "agent" ? shape(entry.parts) : []))).toEqual([["thought"], ["thought"]]);
      const found = held(c).filter((item) => item.markdown !== null);
      expect(found.map((item) => [item.markdown, item.folds.length])).toEqual([
        ["Start the review.", 0],
        ["Yes: the cache is fixed.", 0],
      ]);
    }
  });

  it("keep a message whole across a wake that comes between two waits", () => {
    const c = new Conversation(() => 0);
    const events: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "Is the cache fixed?", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "text", block: "b-1", parent: null, text: "Not yet: the review is still running.", done: true },
      { type: "toolStarted", call: "w-1", parent: null, name: WAIT, kind: "mcp" },
      { type: "toolFinished", call: "w-1", parent: null, output: "Fix the cache stopped.", error: false, truncated: false, changes: [] },
      { type: "message", message: "wake", state: "taken", error: null, text: "From Chord: Fix the cache stopped.", images: [] },
      { type: "toolStarted", call: "w-2", parent: null, name: WAIT, kind: "mcp" },
    ];
    for (const event of events) c.apply(event);
    const runs = c.entries.filter((entry) => entry.kind === "agent");
    expect(runs).toHaveLength(2);
    expect(runs.map((run) => (run.kind === "agent" ? shape(run.parts) : []))).toEqual([["text"], []]);
    const last = runs[1];
    expect(last.kind === "agent" && nowDoing(c, last.parts)).toBe("Waiting on the sessions it started");
  });
});

describe("what the agent is doing now", () => {
  const conversation = () => {
    const c = new Conversation(() => 0);
    c.apply({ type: "turnStarted", messages: [] });
    return c;
  };

  it("names the call that runs, a subagent's own first", () => {
    const parts: Part[] = [
      call({ done: false, tool: "agent", name: "Task", parts: [call({ done: false, tool: "read", name: "Read", input: { file_path: "/a/b" } })] }),
    ];
    expect(runningCall(parts)?.name).toBe("Read");
    expect(nowDoing(conversation(), parts)).toBe("Reading /a/b");
  });

  it("is thinking, working, or nothing to say while text streams", () => {
    expect(nowDoing(conversation(), [text({ kind: "thinking", done: false })])).toBe("Thinking");
    expect(nowDoing(conversation(), [text({ done: false })])).toBeNull();
    expect(nowDoing(conversation(), [text()])).toBe("Working");
  });

  it("waits for an answer, stops, compacts and retries, in that order", () => {
    const c = conversation();
    c.apply({ type: "retrying", message: "overloaded", attempt: 2, attempts: 5 });
    expect(nowDoing(c, [])).toBe("Retrying after an error, attempt 2 of 5: overloaded");
    c.apply({ type: "compacting" });
    expect(nowDoing(c, [])).toBe("Compacting the conversation");
    c.interrupting = true;
    expect(nowDoing(c, [])).toBe("Stopping");
    c.apply({
      type: "questionAsked",
      request: "q",
      call: null,
      parent: null,
      questions: [],
    });
    expect(nowDoing(c, [])).toBe("Waiting for your answer");
  });

  it("waits on subagents that will report once no turn runs", () => {
    const c = new Conversation(() => 0);
    c.apply({ type: "taskStarted", task: "t", call: null, kind: "agent", description: null, prompt: null, background: true, ambient: false });
    c.apply({ type: "state", state: "working" });
    expect(nowDoing(c, [])).toBe("Waiting on 1 subagent to report");
  });
});

describe("whose run it is", () => {
  it("is the model's name, or the agent's own where the model is its default", () => {
    const c = new Conversation(() => 0);
    expect(speaker(c, null, "Claude")).toBe("Claude");
    expect(speaker(c, "default", "Claude")).toBe("Claude");
    expect(speaker(c, "opus", "Claude")).toBe("opus");
    c.apply({
      type: "ready",
      sessionId: "s",
      model: null,
      mode: null,
      effort: null,
      version: null,
      models: [{ value: "sonnet", name: "Sonnet 5.5 (fast)", description: null, efforts: [] }],
      modes: [],
      efforts: [],
      commands: [],
    });
    expect(speaker(c, "sonnet", "Claude")).toBe("Sonnet 5.5");
    expect(speaker(c, "claude-sonnet-5-5", "Claude")).toBe("Sonnet 5.5");
    expect(speaker(c, "claude-unknown-9", "Claude")).toBe("claude-unknown-9");
  });
});

describe("the sessions a run started", () => {
  it("are read off what Chord's start answered", () => {
    expect(
      startedIds([
        call({ tool: "mcp", name: "mcp__chord__start", result: "Started session abc-1 in demo. It has the prompt." }),
        call({ tool: "mcp", name: "chord/start", result: "Started session abc-2 in demo. It has the prompt." }),
        call({ tool: "mcp", name: "mcp__chord__start", error: true, result: "Started session no in x. " }),
        call({ tool: "command", name: "Bash", result: "Started session not-a-start in x. " }),
        call({ tool: "mcp", name: "mcp__chord__start", done: false }),
      ]),
    ).toEqual(["abc-1", "abc-2"]);
  });
});

describe("a permission request, in words", () => {
  const asked = (tool: string, input: unknown, path: string | null = null) =>
    ({
      type: "permissionAsked",
      request: "r",
      call: null,
      parent: null,
      tool,
      input,
      truncated: false,
      description: null,
      path,
      readsOnly: false,
      choices: [],
    }) as Extract<IntegratedEventBody, { type: "permissionAsked" }>;

  it("says what the agent asks to do, and to what, by the call's kind and the shape of its input", () => {
    const command = call({ tool: "command" });
    expect(asks(asked("Bash", { command: "cargo test" }), command)).toEqual({ lead: ["run"], object: "cargo test", shape: "command" });
    expect(asks(asked("commandExecution", { command: "/bin/zsh -lc 'touch made.txt'", cwd: "/r" }), command)).toEqual({
      lead: ["run"],
      object: "/bin/zsh -lc 'touch made.txt'",
      shape: "command",
    });
    expect(asks(asked("Edit", { file_path: "/a", old_string: "x", new_string: "y" }))).toEqual({ lead: ["edit"], object: "/a", shape: "path" });
    expect(asks(asked("Write", { file_path: "/b", content: "x" }))).toEqual({ lead: ["write"], object: "/b", shape: "path" });
    expect(
      asks(asked("fileChange", { changes: [{ path: "/r/a.ts", diff: "" }, { path: "/r/b.ts", diff: "" }] }, "/r"), call({ tool: "edit", name: "fileChange" })),
    ).toEqual({ lead: ["edit"], object: "/r/a.ts and 1 more", shape: "path" });
    expect(asks(asked("anything", { file_path: "/c" }), call({ tool: "read", name: "anything" }))).toEqual({ lead: ["read"], object: "/c", shape: "path" });
    expect(asks(asked("WebFetch", { url: "https://x" }))).toEqual({ lead: ["fetch"], object: "https://x", shape: "name" });
    expect(asks(asked("webSearch", { query: "q" }), call({ tool: "web", name: "webSearch" }))).toEqual({
      lead: ["search the web for"],
      object: "q",
      shape: "name",
    });
    expect(asks(asked("anything", { plan: "1. do it" }), call({ plan: true }))).toEqual({ lead: ["go ahead with the plan"], object: null, shape: null });
    expect(asks(asked("ExitPlanMode", { plan: "x" }))).toEqual({ lead: ["use"], object: "ExitPlanMode", shape: "name" });
    expect(asks(asked("mcp__github__merge", {}))).toEqual({ lead: ["use ", { name: "github" }, "'s"], object: "merge", shape: "name" });
    expect(asks(asked("permissions", { network: true }))).toEqual({ lead: ["use"], object: "permissions", shape: "name" });
  });

  it("names each choice and what it remembers", () => {
    const offer = (choice: PermissionOffer["choice"], remembers: string | null = null, message = false) => ({
      choice,
      remembers,
      message,
    });
    expect(choiceLabel(offer("allow"))).toBe("Allow once");
    expect(choiceLabel(offer("allowSession"))).toBe("Allow for this session");
    expect(choiceLabel(offer("allowAlways"))).toBe("Always allow");
    expect(choiceLabel(offer("deny"))).toBe("Don't allow");
    expect(choiceLabel(offer("cancel"))).toBe("Don't allow, and stop");
    expect(choiceMeans(offer("allow"))).toBe("Allows this call and remembers nothing.");
    expect(choiceMeans(offer("allowAlways", "Bash(ls) in this project's uncommitted local settings"))).toBe(
      "Allows this call and remembers Bash(ls) in this project's uncommitted local settings.",
    );
    expect(choiceMeans(offer("deny", null, true))).toContain("You can tell the agent why");
    expect(choiceMeans(offer("cancel"))).toBe("Refuses this call and stops the turn.");
  });

  it("says each choice of another session's request as that session's, and whose folder keeps a rule", () => {
    const offer = (choice: PermissionOffer["choice"], remembers: string | null = null, message = false): PermissionOffer => ({
      choice,
      remembers,
      message,
    });
    const said = (made: PermissionOffer) => choiceMeansIn(made, "Fix the cache", "demo").join("");
    expect(said(offer("allow"))).toBe("Allows this call in Fix the cache and remembers nothing.");
    expect(said(offer("allowSession", "Bash(cargo test:*) for the rest of this session"))).toBe(
      "Allows this call in Fix the cache and remembers Bash(cargo test:*) for the rest of that session.",
    );
    expect(said(offer("allow", "network access for the rest of this turn"))).toBe(
      "Allows this call in Fix the cache and remembers nothing.",
    );
    expect(said(offer("allowSession", "network access for the rest of this turn"))).toBe(
      "Allows this call in Fix the cache and remembers network access for the rest of its turn.",
    );
    expect(said(offer("allowAlways", "Bash(cargo test:*) in this project's uncommitted local settings"))).toBe(
      "Allows this call in Fix the cache and remembers Bash(cargo test:*) in demo's uncommitted local settings, for every session in demo.",
    );
    // Only the end the core adds is said again, never what the agent wrote.
    expect(said(offer("allowSession", "Bash(echo this session) for the rest of this session"))).toBe(
      "Allows this call in Fix the cache and remembers Bash(echo this session) for the rest of that session.",
    );
    expect(said(offer("allowAlways", "commands that start with cargo in Codex's rules, from now on"))).toBe(
      "Allows this call in Fix the cache and remembers commands that start with cargo in Codex's rules, from now on.",
    );
    expect(said(offer("allowSession"))).toBe("Allows this call in Fix the cache and remembers it.");
    expect(said(offer("deny", null, true))).toBe("Refuses this call in Fix the cache and its turn goes on. You can tell it why.");
    expect(said(offer("cancel"))).toBe("Refuses this call and stops Fix the cache's turn.");
  });
});

describe("small words", () => {
  it("reads paths, names and counts", () => {
    expect(inputPath({ notebook_path: "/n" })).toBe("/n");
    expect(inputPath("x")).toBeNull();
    expect(shortPath("/a/b/c/d/e")).toBe("…/c/d/e");
    expect(shortPath("/r/x/y", "/r")).toBe("x/y");
    expect(mcpName("mcp__a__b__c")).toEqual({ server: "a", tool: "b__c" });
    expect(mcpName("Bash")).toBeNull();
    expect(tokens(812)).toBe("812");
    expect(tokens(12_400)).toBe("12k");
    expect(tokens(1_000_000)).toBe("1M");
    expect(tokens(1_250_000)).toBe("1.3M");
  });
});

describe("text the agent chose, as it reads", () => {
  it("shows every character that would change how it reads without being seen", () => {
    expect(revealed("echo safe \u202efr- mr\u202c && ls")).toEqual([
      { text: "echo safe ", unseen: false },
      { text: "⟨U+202E⟩", unseen: true },
      { text: "fr- mr", unseen: false },
      { text: "⟨U+202C⟩", unseen: true },
      { text: " && ls", unseen: false },
    ]);
    const all = "\u0000\u001b\u007f\u0085\u061c\u200b\u200d\u200f\u2028\u202a\u2066\u2069\u2060\ufeff";
    expect(revealed(all).every((part) => part.unseen)).toBe(true);
    expect(revealed(all)).toHaveLength(14);
  });

  it("takes the hidden characters from Unicode's own categories", () => {
    const unseen = (text: string) => revealed(text).filter((part) => part.unseen).map((part) => part.text);
    // Tag characters after ls, which read as plain ls.
    expect(unseen("ls\u{E0020}\u{E0072}\u{E006D}\u{E007F}")).toEqual(["⟨U+E0020⟩", "⟨U+E0072⟩", "⟨U+E006D⟩", "⟨U+E007F⟩"]);
    // A soft hyphen in curl.
    expect(unseen("c\u00adurl")).toEqual(["⟨U+00AD⟩"]);
    // Variation selectors, and the Hangul fillers.
    expect(unseen("a\ufe0fb\ufe00\u{E0100}")).toEqual(["⟨U+FE0F⟩", "⟨U+FE00⟩", "⟨U+E0100⟩"]);
    expect(unseen("\u115f\u1160\u3164\uffa0")).toEqual(["⟨U+115F⟩", "⟨U+1160⟩", "⟨U+3164⟩", "⟨U+FFA0⟩"]);
    // The combining grapheme joiner, Mongolian vowel separator, and the
    // line and paragraph separators.
    expect(unseen("\u034f\u180e\u2028\u2029")).toHaveLength(4);
  });

  it("leaves line breaks, tabs and ordinary text alone", () => {
    expect(revealed("a\tb\nc ü 日本")).toEqual([{ text: "a\tb\nc ü 日本", unseen: false }]);
    expect(revealed("")).toEqual([{ text: "", unseen: false }]);
  });
});

describe("a Codex-shaped call", () => {
  it("is titled by its kind and the shape of its input", () => {
    expect(stepTitle(call({ name: "commandExecution", input: { command: "/bin/zsh -lc 'ls'", cwd: "/r" } }))).toEqual({
      lead: ["Ran"],
      object: "/bin/zsh -lc 'ls'",
    });
    expect(
      stepTitle(
        call({ tool: "edit", name: "fileChange", input: { changes: [{ path: "/r/a.ts" }, { path: "/r/b.ts" }] }, changes: [] }),
        "/r",
      ),
    ).toEqual({ lead: ["Edited"], object: "a.ts and 1 more" });
    expect(stepTitle(call({ tool: "agent", name: "spawnAgent", input: { prompt: "Look at the scan\nthen report" } }))).toEqual({
      lead: ["A subagent worked on"],
      object: "Look at the scan …",
    });
    expect(stepTitle(call({ tool: "read", name: "imageView", input: { path: "/r/shot.png" } }), "/r")).toEqual({
      lead: ["Read"],
      object: "shot.png",
    });
    expect(stepTitle(call({ tool: "web", name: "webSearch", input: { query: null } }))).toEqual({ lead: ["Used"], object: "webSearch" });
  });

  it("speaks under the agent's own name on its default model", () => {
    const c = new Conversation(() => 0);
    expect(speaker(c, null, "Codex")).toBe("Codex");
    expect(speaker(c, "gpt-5-codex", "Codex")).toBe("gpt-5-codex");
  });

  it("says earlier messages could not be read and why, on one short line, or only that they are not shown", () => {
    expect(notRead("Codex does not have this conversation")).toBe(
      "could not be read: Codex does not have this conversation.",
    );
    expect(notRead("codex is not on your PATH.\nmore")).toBe("could not be read: codex is not on your PATH.");
    const long = notRead("x".repeat(400));
    expect(long.length).toBeLessThan(200);
    expect(long.endsWith("….")).toBe(true);
    expect(notRead(null)).toBe("are not shown here.");
    expect(notRead("  ")).toBe("are not shown here.");
  });
});

describe("a permission request that could be read as something else", () => {
  const asked = (tool: string, input: unknown, path: string | null = null) =>
    ({
      type: "permissionAsked",
      request: "r",
      call: null,
      parent: null,
      tool,
      input,
      truncated: false,
      description: null,
      path,
      readsOnly: false,
      choices: [],
    }) as Extract<IntegratedEventBody, { type: "permissionAsked" }>;

  it("names a tool of an MCP server as one, whatever its input holds", () => {
    expect(asks(asked("mcp__deploy__run", { command: "ls" }))).toEqual({ lead: ["use ", { name: "deploy" }, "'s"], object: "run", shape: "name" });
  });

  it("says run only for a call known to run a command, and names the tool of one whose kind is not known", () => {
    // The reviewer's case: no call id, so no kind, and a tool that is not a
    // command carrying a command field.
    expect(asks(asked("DeleteRepository", { command: "ls" }))).toEqual({
      lead: ["use ", { name: "DeleteRepository" }, " to run"],
      object: "ls",
      shape: "command",
    });
    expect(asks(asked("Edit", { command: "ls", file_path: "/r/a" }), call({ tool: "edit", name: "Edit" }))).toEqual({
      lead: ["edit"],
      object: "/r/a",
      shape: "path",
    });
    expect(asks(asked("Thing", { command: "ls" }), call({ tool: "other", name: "Thing" }))).toEqual({
      lead: ["use"],
      object: "Thing",
      shape: "name",
    });
    expect(asks(asked("Bash", { command: "ls" }), call({ tool: "command" })).lead).toEqual(["run"]);
  });

  it("names every path it touches, each change's and a place the core says", () => {
    expect(
      requestPaths(
        asked("fileChange", { changes: [{ path: "/r/a.ts" }, { path: "/etc/hosts", move_path: "/tmp/x" }] }, "/r"),
      ),
    ).toEqual(["/r/a.ts", "/etc/hosts", "/tmp/x", "/r"]);
    expect(requestPaths(asked("commandExecution", { command: "curl x" }, "example.com"))).toEqual([]);
    // The folder a command runs in is one of the paths it touches.
    expect(requestPaths(asked("commandExecution", { command: "ls", cwd: "/" }))).toEqual(["/"]);
  });
});

describe("where a path lies", () => {
  const ROOT = "/home/ada/src/demo";
  it("is inside only when it plainly resolves into the project", () => {
    expect(place(`${ROOT}/src/a.ts`, ROOT)).toEqual({ text: "src/a.ts", where: "inside" });
    expect(place("src/a.ts", ROOT)).toEqual({ text: "src/a.ts", where: "inside" });
    expect(place(`${ROOT}/src/../b.ts`, ROOT)).toEqual({ text: `${ROOT}/src/../b.ts`, where: "inside" });
    expect(place(ROOT, ROOT).where).toBe("inside");
  });

  it("marks what climbs out, starts at a home folder, or runs elsewhere", () => {
    // The reviewer's cases.
    expect(place("~/.ssh/authorized_keys", ROOT).where).toBe("unknown");
    expect(place("../../.zshrc", ROOT)).toEqual({ text: "../../.zshrc", where: "outside" });
    expect(place("/", ROOT).where).toBe("outside");
    expect(place("a.txt", ROOT, "/")).toEqual({ text: "a.txt", where: "outside" });
    expect(place(`${ROOT}/../other/x`, ROOT).where).toBe("outside");
    expect(place(`${ROOT}-evil/x`, ROOT).where).toBe("outside");
    expect(place("$HOME/.zshrc", ROOT).where).toBe("unknown");
    expect(place("src/*.ts", ROOT).where).toBe("unknown");
    expect(place("a.txt", ROOT, "~/elsewhere").where).toBe("unknown");
    expect(place("src/a.ts", null).where).toBe("unknown");
  });
});

describe("a name an MCP server gave", () => {
  const asked = (tool: string, input: unknown) =>
    ({
      type: "permissionAsked",
      request: "r",
      call: null,
      parent: null,
      tool,
      input,
      truncated: false,
      description: null,
      path: null,
      readsOnly: false,
      choices: [],
    }) as Extract<IntegratedEventBody, { type: "permissionAsked" }>;

  it("stands apart from the words around it", () => {
    const server = "git\u202ebuh";
    const what = asks(asked("mcp__" + server + "__push", {}));
    expect(what.lead).toEqual(["use ", { name: server }, "'s"]);
    expect(stepTitle(call({ tool: "mcp", name: "mcp__" + server + "__push" })).lead).toEqual(["Used ", { name: server }, "'s"]);
    expect(phraseText(what)).toBe(`use ${server}'s push`);
  });
});

describe("Chord's own tools in a step's title", () => {
  const rows: Record<string, string> = { "s-1": "Fix the flake", "s-2": "Tidy the docs" };
  let watching: string[] | null = null;
  const own = (tool: string, input: unknown, over: Partial<ToolCall> = {}) =>
    phraseText(stepTitle(call({ tool: "mcp", name: `mcp__chord__${tool}`, input, ...over })));

  beforeEach(() => {
    watching = null;
    nameSessionsBy({ named: (id) => rows[id] ?? null, watching: () => watching });
  });
  afterEach(() => nameSessionsBy({ named: () => null, watching: () => null }));

  it("names a session by its row, running and done", () => {
    expect(own("wait", { session: "s-1" }, { done: false })).toBe("Waiting on “Fix the flake”");
    expect(own("wait", { session: "s-1" })).toBe("Waited on “Fix the flake”");
    expect(own("send", { session: "s-2", text: "go" }, { done: false })).toBe("Writing to “Tidy the docs”");
    expect(own("send", { session: "s-2", text: "go" })).toBe("Wrote to “Tidy the docs”");
    expect(own("read", { session: "s-1" }, { done: false })).toBe("Reading “Fix the flake”");
    expect(own("read", { session: "s-1" })).toBe("Read “Fix the flake”");
    expect(own("stop", { session: "s-1" }, { done: false })).toBe("Stopping “Fix the flake”");
    expect(own("stop", { session: "s-1" })).toBe("Stopped “Fix the flake”");
  });

  it("never shows an id no row answers to", () => {
    expect(own("wait", { session: "s-9" }, { done: false })).toBe("Waiting on a session");
    expect(own("wait", { session: "s-9" })).toBe("Waited on a session");
    expect(own("send", { session: "s-9", text: "go" })).toBe("Wrote to a session");
    expect(own("read", {}, { done: false })).toBe("Reading a session");
    expect(own("stop", { session: "s-9" }, { done: false })).toBe("Stopping a session");
  });

  it("words a wait that names no session by what it watches", () => {
    expect(own("wait", {}, { done: false })).toBe("Waiting on the sessions it started");
    watching = ["Fix the flake"];
    expect(own("wait", { seconds: 60 }, { done: false })).toBe("Waiting on “Fix the flake”");
    watching = ["a", "b", "c", "d"];
    expect(own("wait", {}, { done: false })).toBe("Waiting on 4 sessions");
    expect(own("wait", {})).toBe("Waited on the sessions it started");
  });

  it("names a start by its row once it answered, else by the name it was given", () => {
    expect(own("start", { name: "Fix the flake", prompt: "p" }, { done: false })).toBe("Starting “Fix the flake”");
    expect(own("start", { prompt: "p" }, { done: false })).toBe("Starting a session");
    expect(own("start", { name: "Given", prompt: "p" }, { result: "Started session s-2 in demo. " })).toBe("Started “Tidy the docs”");
    expect(own("start", { name: "Given", prompt: "p" }, { result: "Started session s-9 in demo. " })).toBe("Started “Given”");
    expect(own("start", { prompt: "p" })).toBe("Started a session");
    // The answer says the mode it begins in, and so does the line.
    expect(
      own(
        "start",
        { name: "Given", prompt: "p" },
        { result: "Started session s-2 in demo. It has the prompt. It begins in Plan mode. Keep calling wait." },
      ),
    ).toBe("Started “Tidy the docs” in Plan mode");
    expect(own("start", { session: "s-1" }, { done: false })).toBe("Resuming “Fix the flake”");
    expect(own("start", { session: "s-1" })).toBe("Resumed “Fix the flake”");
  });

  it("words the other tools for a person", () => {
    expect(own("sessions", {}, { done: false })).toBe("Listing the sessions it started");
    expect(own("sessions", {})).toBe("Listed the sessions it started");
    expect(own("projects", {})).toBe("Listed the open projects");
    expect(own("notify", { text: "Tests green" }, { done: false })).toBe("Leaving a note on its row: “Tests green”");
    expect(own("name", { name: "Plan the release" })).toBe("Named its row: “Plan the release”");
    expect(own("show", { path: "/a/b.ts" })).toBe("Showed /a/b.ts");
    expect(own("diff", { path: "/a/b.ts" }, { done: false })).toBe("Showing the changes in /a/b.ts");
    expect(own("present", { files: ["/a/one.png", "/a/two.pdf"] })).toBe("Presented /a/one.png and 1 more");
    expect(own("selection", {}, { done: false })).toBe("Looking at what you have open");
    expect(own("terminal", { command: "npm run dev" })).toBe("Opened a terminal for npm run dev");
    expect(own("browser_open", { url: "https://a.b" }, { done: false })).toBe("Opening https://a.b");
    expect(own("browser_navigate", { url: "https://a.b" })).toBe("Went to https://a.b");
    expect(own("browser_navigate", { action: "reload" }, { done: false })).toBe("Reloading the page");
    expect(own("browser_navigate", { action: "back" })).toBe("Went back a page");
    expect(own("browser_click", { ref: "e1" }, { done: false })).toBe("Clicking in the page");
    expect(own("browser_type", { ref: "e1", text: "secret" })).toBe("Typed in the page");
    expect(own("browser_snapshot", {})).toBe("Read the page");
    expect(own("browser_screenshot", {}, { done: false })).toBe("Taking a screenshot of the page");
    expect(own("browser_console", {})).toBe("Read the page's console");
    expect(own("browser_eval", { script: "1" })).toBe("Ran a script in the page");
    expect(own("browser_tabs", {})).toBe("Listed the open tabs");
    expect(own("browser_close", { tab: 1 }, { done: false })).toBe("Closing a tab");
    expect(own("settings", {})).toBe("Read Chord's settings");
    expect(own("settings_change", {}, { done: false })).toBe("Changing Chord's settings");
    expect(own("theme_save", { name: "dusk", label: "Dusk" })).toBe("Saved the theme “Dusk”");
    expect(own("styles_write", { css: "" })).toBe("Wrote Chord's stylesheet");
    expect(own("harness_save", { manifest: { id: "kestrel" } }, { done: false })).toBe("Adding the harness “kestrel”");
    expect(own("harness_save", { manifest: { id: "kestrel" }, replaces: "kestrel.toml" })).toBe(
      "Changed the harness “kestrel”",
    );
    expect(own("harness_save", {})).toBe("Added a harness");
    expect(own("git_status", {}, { done: false })).toBe("Checking the git status");
    expect(own("git_log", {})).toBe("Read the git log");
    expect(own("git_commit", { message: "fix: a" })).toBe("Committed “fix: a”");
    expect(own("todos_add", { text: "Ship" }, { done: false })).toBe("Adding a todo “Ship”");
    expect(own("todos_finish", {})).toBe("Finished a todo");
    expect(own("todos_list", {})).toBe("Listed the todos");
  });

  it("draws a name in the text's own type between quotes, and a count after the thing", () => {
    const named = stepTitle(call({ tool: "mcp", name: "mcp__chord__send", input: { session: "s-1" } }));
    expect(named).toEqual({ lead: ["Wrote to"], object: "Fix the flake", quoted: true });
    const files = stepTitle(call({ tool: "mcp", name: "mcp__chord__present", input: { files: ["/a/one.png", "/a/two.pdf", "/a/three.svg"] } }));
    expect(files).toEqual({ lead: ["Presented"], object: "/a/one.png", tail: "and 2 more" });
  });

  it("asks in the same words, as what the agent would do", () => {
    const ask = (tool: string, input: unknown) =>
      phraseText(
        asks({
          type: "permissionAsked",
          request: "r",
          call: null,
          parent: null,
          tool,
          input,
          truncated: false,
          description: null,
          path: null,
          readsOnly: false,
          choices: [],
        }),
      );
    expect(ask("mcp__chord__start", { name: "Fix the flake", prompt: "p" })).toBe("start “Fix the flake”");
    expect(ask("mcp__chord__send", { session: "s-2", text: "go" })).toBe("write to “Tidy the docs”");
    expect(ask("mcp__chord__browser_open", { url: "https://a.b/c" })).toBe("open https://a.b/c");
    expect(ask("mcp__chord__show", { path: "/a/b/c/d.ts" })).toBe("show /a/b/c/d.ts");
    expect(ask("mcp__chord__sessions", {})).toBe("list the sessions it started");
    expect(ask("mcp__Linear__list_issues", {})).toBe("use Linear's list_issues");
    expect(ask("mcp__chord__no_such_tool", {})).toBe("use Chord's no_such_tool");
  });

  it("leaves other servers' tools in the general wording", () => {
    expect(stepTitle(call({ tool: "mcp", name: "mcp__github__list_issues", done: false }))).toEqual({
      lead: ["Using ", { name: "github" }, "'s"],
      object: "list_issues",
    });
    expect(stepTitle(call({ tool: "mcp", name: "mcp__Linear__list_issues" })).lead).toEqual(["Used ", { name: "Linear" }, "'s"]);
    expect(own("no_such_tool", {})).toBe("Used Chord's no_such_tool");
  });
});

describe("an address", () => {
  it("is read after trimming, whatever its slashes, and names the host it leads to", () => {
    // The reviewer's cases.
    expect(address("https:github.com@evil.example/")).toMatchObject({ host: "evil.example" });
    expect(address(" https://github.com@evil.example/")).toMatchObject({ host: "evil.example" });
    expect(address("https://example.com/a")).toEqual({ host: "example.com", other: null, warnings: [] });
    expect(address("http://example.com:8080/x")).toEqual({ host: "example.com:8080", other: null, warnings: [] });
    expect(address("not an address")).toBeNull();
    expect(address("mailto:a@b.c")).toBeNull();
  });

  it("says what in its authority could mislead", () => {
    expect(address("https:github.com@evil.example/")!.warnings).toEqual(["it names a user before the host"]);
    expect(address("https://аpple.com/")!.warnings).toEqual(["its host mixes scripts"]);
  });

  it("names both hosts where two readers of it disagree", () => {
    // The URL standard reads the backslash as a slash and goes to
    // github.com; a client like curl takes all before the @ as a user and
    // goes to evil.example.
    expect(address("https://github.com\\@evil.example/")).toEqual({
      host: "github.com",
      other: "evil.example",
      warnings: ["it names a user before the host", "it holds a backslash"],
    });
  });
});

describe("what a read says of the messages a session was sent", () => {
  it("reports a failure without repeating the last answer and keeps a distinct error", () => {
    const read = (error: string) => {
      const c = new Conversation(() => 0);
      c.apply({ type: "turnStarted", messages: [] });
      c.apply({ type: "text", block: "a", parent: null, text: "All done.", done: true });
      c.apply({ type: "turnEnded", outcome: "failed", error, totalCostUsd: null, durationMs: null, usage: null });
      return lastRun(c, 10);
    };
    expect(read("All done.")).toBe("All done.\nThe harness reported a failure.");
    expect(read("Connection lost")).toBe("All done.\nThe turn failed: Connection lost");
  });

  it("gives the user's own words without Chord's note, and another session's words as sent", () => {
    const c = new Conversation(() => 0);
    const note = `${REPORTS_HEAD}\nSession sid-1 stopped working. It has left no line.`;
    c.sending("u1", `${note}\n\nHow is it going?`);
    c.sending("s1", `${note}\n\nFrom the starter`);
    c.apply({ type: "message", message: "u1", state: "queued", error: null, text: null, images: [] });
    c.apply({ type: "message", message: "s1", state: "queued", error: null, text: null, images: [] });
    const said = lastRun(c, 10, (message) => (message.id === "s1" ? "session 1" : null));
    expect(said).toContain("A message from the user waits for the turn: How is it going?");
    expect(said).toContain(`A message from session 1 waits for the turn: ${note}`);
  });
});

describe("the times a thread shows", () => {
  // Wednesday 4 March 2026, at noon where the tests run.
  const now = new Date(2026, 2, 4, 12, 0).getTime();
  const at = (day: number, hour: number) => new Date(2026, 2, day, hour, 0).getTime();
  const weekday = (time: number) => new Date(time).toLocaleDateString([], { weekday: "short" });

  it("names a day as today, by its weekday within the week, and by its date further back", () => {
    expect(dayName(at(4, 9), now)).toBe("today");
    expect(dayName(at(3, 23), now)).toBe(weekday(at(3, 23)));
    expect(dayName(at(26, 9) - 7 * 86_400_000, now)).not.toBe(weekday(at(26, 9) - 7 * 86_400_000));
    const older = new Date(2026, 1, 20, 9).getTime();
    expect(dayName(older, now)).toBe(
      new Date(older).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" }),
    );
    const lastYear = new Date(2025, 11, 20, 9).getTime();
    expect(dayName(lastYear, now)).toContain("2025");
  });

  it("sets a time before an entry that comes after a quiet while, and before none that follow closely", () => {
    const min = (n: number) => at(4, 9) + n * 60_000;
    const entries = [
      { key: "a", at: min(0) },
      { key: "b", at: min(2) },
      { key: "c", at: min(4.9) },
      { key: "d", at: min(30) },
      { key: "e", at: min(31) },
    ];
    expect([...timeBreaks(entries, now)]).toEqual([["d", clock(min(30))]]);
  });

  it("measures the quiet from the last entry with a time, and skips entries that have none", () => {
    const base = at(4, 9);
    const entries = [
      { key: "a", at: base },
      { key: "note", at: null },
      { key: "b", at: base + 10 * 60_000 },
    ];
    expect([...timeBreaks(entries, now).keys()]).toEqual(["b"]);
  });

  it("names the day on a time that is not today's, and sets one before the first entry only then", () => {
    expect([...timeBreaks([{ key: "a", at: at(4, 9) }, { key: "b", at: at(4, 9) + 60_000 }], now)]).toEqual([]);
    expect([...timeBreaks([{ key: "a", at: at(2, 9) }, { key: "b", at: at(2, 9) + 60_000 }], now)]).toEqual([
      ["a", `${weekday(at(2, 9))} ${clock(at(2, 9))}`],
    ]);
    const across = timeBreaks([{ key: "a", at: at(3, 23) }, { key: "b", at: at(4, 0) + 60_000 }], now);
    expect(across.get("b")).toBe(clock(at(4, 0) + 60_000));
  });
});


describe("what the thread holds, drawn or not", () => {
  /** A turn that answers a question with a command, then a subagent that
      reads a file, then says what it found. */
  const conversation = () => {
    const c = new Conversation(() => 0);
    const events: IntegratedEventBody[] = [
      { type: "message", message: "m-1", state: "sent", error: null, text: "Where is the Counter?", images: [] },
      { type: "turnStarted", messages: ["m-1"] },
      { type: "toolStarted", call: "c-1", parent: null, name: "Bash", kind: "command" },
      { type: "toolInput", call: "c-1", parent: null, delta: null, input: { command: "grep -rn counter src" }, truncated: false },
      { type: "toolFinished", call: "c-1", parent: null, output: "src/count.ts:1", error: false, truncated: false, changes: [] },
      { type: "toolStarted", call: "c-2", parent: null, name: "Task", kind: "agent" },
      { type: "toolStarted", call: "c-3", parent: "c-2", name: "Read", kind: "read" },
      { type: "toolFinished", call: "c-3", parent: "c-2", output: "let counter = 0;", error: false, truncated: false, changes: [] },
      { type: "toolFinished", call: "c-2", parent: null, output: "done", error: false, truncated: false, changes: [] },
      { type: "text", block: "b-1", parent: null, text: "The counter is in `src/count.ts`.", done: true },
      { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1000, usage: null },
    ];
    for (const event of events) c.apply(event);
    return c;
  };

  it("finds every message, block and call, with the entry it is in and the folds around it", () => {
    const c = conversation();
    const run = c.entries.find((entry) => entry.kind === "agent")!.key;
    const user = c.entries.find((entry) => entry.kind === "user")!.key;
    const work = foldKey("work", c.call("c-1")!);
    // A call is held by its row, then by what its step shows; a
    // subagent's run comes before the output of the call that started it.
    expect(held(c).map((one) => one.key)).toEqual(["m-1", "c-1", "c-1:shows", "c-2", "c-3", "c-3:shows", "c-2:shows", "b-1"]);
    expect(locate(c, "m-1")).toMatchObject({ entry: user, folds: [] });
    expect(locate(c, "b-1")).toMatchObject({ entry: run, folds: [] });
    expect(locate(c, "c-1")).toMatchObject({ entry: run, folds: [work] });
    expect(held(c).find((one) => one.key === "c-1:shows")).toMatchObject({ folds: [work, foldKey("step", c.call("c-1")!)] });
    // A subagent's call is behind the work's fold, the step of the call
    // that started it, and its own run's fold of work.
    expect(locate(c, "c-3")).toMatchObject({
      entry: run,
      folds: [work, foldKey("step", c.call("c-2")!), foldKey("work", c.call("c-3")!)],
    });
    expect(locate(c, "nothing")).toBeNull();
  });

  it("holds what each shows: a row's object, the output under it, and what the agent wrote as Markdown", () => {
    const c = conversation();
    const shows = (key: string) => held(c).find((one) => one.key === key)!;
    expect(shows("m-1")).toMatchObject({ text: "Where is the Counter?", markdown: null });
    expect(shows("c-1")).toMatchObject({ text: "grep -rn counter src" });
    // A short command is the row's whole; under it is the output.
    expect(shows("c-1:shows")).toMatchObject({ text: "src/count.ts:1" });
    expect(shows("c-3:shows")).toMatchObject({ text: "let counter = 0;" });
    expect(shows("c-2:shows")).toMatchObject({ text: "done" });
    expect(shows("b-1")).toMatchObject({ text: "", markdown: "The counter is in `src/count.ts`." });
  });

  it("holds an input as its step shows it, a change's lines and a message still waiting, and not the error said where it resumes", () => {
    const c = conversation();
    const events: IntegratedEventBody[] = [
      { type: "message", message: "m-2", state: "sent", error: null, text: "Fix the path", images: [] },
      { type: "turnStarted", messages: ["m-2"] },
      { type: "toolStarted", call: "c-4", parent: null, name: "Edit", kind: "edit" },
      {
        type: "toolInput", call: "c-4", parent: null, delta: null, truncated: false,
        input: { file_path: "C:\\repo\\src\\count.ts", old_string: 'say("hi")', new_string: 'say("bye")' },
      },
      {
        type: "toolFinished", call: "c-4", parent: null, output: "", error: false, truncated: false,
        changes: [{ path: "C:\\repo\\src\\count.ts", kind: "update", to: null, content: null, truncated: false,
          hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: ['-say("hi")', '+say("farewell")'] }] }],
      },
      { type: "toolStarted", call: "c-5", parent: null, name: "Grep", kind: "search" },
      { type: "toolInput", call: "c-5", parent: null, delta: null, truncated: false, input: { pattern: "say", glob: "*.ts" } },
      { type: "toolFinished", call: "c-5", parent: null, output: "", error: false, truncated: false, changes: [] },
      { type: "message", message: "m-3", state: "queued", error: null, text: "And the tests", images: [] },
    ];
    for (const event of events) c.apply(event);
    const shows = (key: string) => held(c).find((one) => one.key === key)!;
    // An edit with its changes shows them, not its input: the path and the
    // lines without their marks.
    expect(shows("c-4:shows").text).toBe('C:\\repo\\src\\count.ts\nsay("hi")\nsay("farewell")');
    // Other input shows as its fields' values, but what the row says.
    expect(shows("c-5")).toMatchObject({ text: "say" });
    expect(shows("c-5:shows")).toMatchObject({ text: "*.ts" });
    expect(locate(c, "m-3")).toMatchObject({ entry: null, folds: [] });
    // What the user told the agent when refusing a call, without its label.
    c.apply({ type: "toolStarted", call: "c-6", parent: null, name: "Bash", kind: "command" });
    c.apply({ type: "toolInput", call: "c-6", parent: null, delta: null, truncated: false, input: { command: "rm -rf build" } });
    c.apply({ type: "permissionAsked", request: "r-6", call: "c-6", parent: null, tool: "Bash", input: { command: "rm -rf build" }, truncated: false, description: null, path: null, readsOnly: false, choices: [] });
    c.apply({ type: "answered", request: "r-6", choice: "deny", answers: null, message: "Keep the build folder" });
    c.apply({ type: "toolFinished", call: "c-6", parent: null, output: "denied", error: true, truncated: false, changes: [] });
    expect(shows("c-6:shows").text).toBe("denied\nKeep the build folder");
    const over = conversation();
    over.apply({ type: "error", kind: "process", message: "the agent crashed" });
    over.apply({ type: "ended", code: 1, clean: false });
    expect(held(over).some((one) => one.text.includes("crashed"))).toBe(false);
  });

  it("shows a character that changes how text reads as its marker, as the thread draws it", () => {
    const c = new Conversation(() => 0);
    c.apply({ type: "message", message: "m-1", state: "sent", error: null, text: "a\u202eb", images: [] });
    expect(held(c)[0].text).toBe("a⟨U+202E⟩b");
  });
});

describe("a command the user ran, in the thread", () => {
  const ran = (over: Partial<Command> = {}): Command => ({
    id: "k-1",
    text: "npm test",
    state: "done",
    output: "",
    exitCode: 0,
    truncated: false,
    error: null,
    gap: false,
    at: null,
    placed: true,
    ...over,
  });
  const told = (command: string, state: Command["state"], output: string | null = null) =>
    ({ type: "command", command, state, text: "npm test", exitCode: null, output, truncated: false, error: null }) as IntegratedEventBody;

  it("says how it ended when that is news, and nothing while it runs or once it went well", () => {
    expect(commandEnd(ran())).toBeNull();
    expect(commandEnd(ran({ exitCode: null }))).toBeNull();
    expect(commandEnd(ran({ exitCode: 2 }))).toEqual({ text: "Exit code 2", bad: true });
    expect(commandEnd(ran({ state: "stopped", exitCode: null }))).toEqual({ text: "Stopped", bad: false });
    expect(commandEnd(ran({ state: "timedOut", exitCode: null }))).toEqual({ text: "Timed out", bad: false });
    expect(commandEnd(ran({ state: "failed", exitCode: null, error: "no shell to run it in" }))).toEqual({
      text: "no shell to run it in",
      bad: true,
    });
    expect(commandEnd(ran({ state: "failed", exitCode: null }))).toEqual({ text: "Could not run", bad: true });
    expect(commandEnd(ran({ state: "dropped", exitCode: null, error: "the session ended while it ran" }))).toEqual({
      text: "Not finished: the session ended while it ran",
      bad: true,
    });
    expect(commandEnd(ran({ state: "dropped", exitCode: null }))).toEqual({ text: "Not finished", bad: true });
    for (const state of ["sending", "queued", "running"] as const) expect(commandEnd(ran({ state, exitCode: null }))).toBeNull();
  });

  it("says the error the core gave under any command that ended, as bad news", () => {
    const error = "the agent was not given the command: broken pipe";
    expect(commandEnd(ran({ error }))).toEqual({ text: `Ran: ${error}`, bad: true });
    expect(commandEnd(ran({ exitCode: 2, error }))).toEqual({ text: `Exit code 2: ${error}`, bad: true });
    expect(commandEnd(ran({ state: "stopped", exitCode: null, error }))).toEqual({ text: `Stopped: ${error}`, bad: true });
    expect(commandEnd(ran({ state: "timedOut", exitCode: null, error }))).toEqual({ text: `Timed out: ${error}`, bad: true });
  });

  it("counts the lines it printed, a newline at the end closing the last", () => {
    expect(lineCount("")).toBe(0);
    expect(lineCount("a")).toBe(1);
    expect(lineCount("a\n")).toBe(1);
    expect(lineCount("a\nb")).toBe(2);
    expect(lineCount("a\nb\n")).toBe(2);
    expect(lineCount("\n\n")).toBe(2);
  });

  it("is held as its line with the ! and the output under it, in the thread and under it", () => {
    const c = new Conversation(() => 1_000);
    c.apply(told("k-1", "running"));
    // Nothing printed yet: its line is all it holds.
    const entry = c.entries.find((one) => one.kind === "command")!.key;
    expect(held(c)).toMatchObject([{ id: "k-1", key: "k-1", entry, folds: [], text: "!npm test", markdown: null }]);
    c.apply({ type: "commandOutput", command: "k-1", delta: "ok 1\n" });
    expect(held(c).map((one) => [one.key, one.text])).toEqual([
      ["k-1", "!npm test"],
      ["k-1:output", "ok 1\n"],
    ]);
    expect(locate(c, "k-1")).toMatchObject({ key: "k-1", entry, folds: [] });
    // One run while a turn runs waits under the thread, in no entry.
    c.apply({ type: "turnStarted", messages: [] });
    c.apply(told("k-2", "running"));
    c.apply({ type: "commandOutput", command: "k-2", delta: "listening" });
    expect(held(c).filter((one) => one.id === "k-2")).toMatchObject([
      { key: "k-2", entry: null, text: "!npm test" },
      { key: "k-2:output", entry: null, text: "listening" },
    ]);
  });

  it("is heard once as its line, as soon as it is told", () => {
    let now = 1_000;
    const c = new Conversation(() => now);
    const heard = new Set<string>();
    const words = { message: (message: { text: string }) => message.text, block: (markdown: string) => markdown };
    now = 2_000;
    c.apply(told("k-1", "running"));
    expect(toHear(c, heard, 500, words)).toEqual(["!npm test"]);
    c.apply({ type: "commandOutput", command: "k-1", delta: "ok" });
    c.apply(told("k-1", "done", "ok"));
    expect(toHear(c, heard, 500, words)).toEqual([]);
  });
});

describe("a reply copied as Markdown", () => {
  const text = (block: string, said: string, kind: "text" | "thinking" = "text"): TextPart => ({
    kind,
    block,
    text: said,
    done: true,
    gap: false,
    at: 0,
    until: 0,
  });

  it("is what the agent said, its text parts joined, without its thinking or its work", () => {
    const tool = { kind: "tool", call: "c1", tool: "command" } as unknown as ToolCall;
    const parts: Part[] = [
      text("a", "\n\nThe cache lives in memory.\n"),
      text("b", "I should check the version.", "thinking"),
      tool,
      text("c", "    indented code\n\nDone.  \n"),
    ];
    expect(replyMarkdown(parts)).toBe("The cache lives in memory.\n\n    indented code\n\nDone.");
  });

  it("is empty for a run that only worked", () => {
    expect(replyMarkdown([text("a", "", "text"), text("b", "hmm", "thinking")])).toBe("");
  });
});

describe("what a screen reader hears of what comes", () => {
  /** A turn read from before, of a message and a reply in `blocks` blocks. */
  const before = (at: number, id: string, blocks: number) => [
    { at, event: { type: "message", message: id, state: "sent", error: null, text: `Asked ${id}`, images: [] } },
    { at, event: { type: "turnStarted", messages: [id] } },
    ...Array.from({ length: blocks }, (_, block) => ({
      at,
      event: { type: "text", block: `${id}-${block}`, parent: null, text: `**Reply** ${id} ${block}`, done: true },
    })),
    { at, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 10, usage: null } },
  ] as { at: number; event: IntegratedEventBody }[];

  it("makes words of each new block once, and never of what was read from before", () => {
    let now = 1_000;
    const c = new Conversation(() => now);
    c.lay({ items: [...before(100, "m1", 6), ...before(200, "m2", 6)], cut: false }, null);
    const told = new Set<string>();
    let made = 0;
    const words = {
      message: (message: { text: string }) => message.text,
      block: (markdown: string) => {
        made += 1;
        return markdown.replace(/\*\*/g, "");
      },
    };
    // A thread opened on what was read hears none of it, at no cost, as
    // often as it asks.
    for (let asked = 0; asked < 5; asked++) expect(toHear(c, told, 500, words)).toEqual([]);
    expect(made).toBe(0);
    // What comes is heard once each, a block once it is whole.
    now = 2_000;
    c.apply({ type: "turnStarted", messages: [] });
    c.apply({ type: "text", block: "live", parent: null, text: "Half", done: false });
    expect(toHear(c, told, 500, words)).toEqual([]);
    c.apply({ type: "text", block: "live", parent: null, text: "**Whole** now", done: true });
    expect(toHear(c, told, 500, words)).toEqual(["Whole now"]);
    for (let asked = 0; asked < 5; asked++) expect(toHear(c, told, 500, words)).toEqual([]);
    expect(made).toBe(1);
    c.apply({ type: "toolStarted", call: "c1", parent: null, name: "Bash", kind: "command" });
    c.apply({ type: "text", block: "after", parent: null, text: "And then", done: true });
    expect(toHear(c, told, 500, words)).toEqual(["And then"]);
    expect(made).toBe(2);
  });
});

describe("Chord's secret tools as steps", () => {
  const run = (input: unknown, done = true) => call({ tool: "mcp", name: "mcp__chord__secret_run", input, done });

  it("says how a run used each secret, by name", () => {
    const env = stepTitle(run({ command: "npm run db:migrate -- --env staging", env: ["DB_PASSWORD"] }));
    expect(env.lead).toEqual(["Ran"]);
    expect(env.object).toBe("npm run db:migrate -- --env staging");
    expect(phraseText(env)).toBe("Ran npm run db:migrate -- --env staging with DB_PASSWORD in its environment");
    expect(phraseText(stepTitle(run({ command: "gh secret set DB_PASSWORD", stdin: "DB_PASSWORD" })))).toBe(
      "Ran gh secret set DB_PASSWORD with DB_PASSWORD on stdin",
    );
    expect(phraseText(stepTitle(run({ command: "ssh box true", askpass: "BOX" }, false)))).toBe(
      "Running ssh box true with BOX for the SSH password",
    );
    expect(phraseText(stepTitle(run({ command: "x", env: ["A", "B"], stdin: "C" })))).toBe(
      "Ran x with A and B in its environment and C on stdin",
    );
  });

  it("says what an ask asked for", () => {
    const ask = call({ tool: "mcp", name: "mcp__chord__secret_ask", input: { name: "DB_PASSWORD", why: "the migration" } });
    expect(phraseText(stepTitle(ask))).toBe("Asked for DB_PASSWORD");
    expect(secretsNamed(ask)).toEqual(["DB_PASSWORD"]);
    expect(phraseText(stepTitle(call({ tool: "mcp", name: "mcp__chord__secret_ask", input: {} })))).toBe("Asked for a secret");
  });

  it("leaves out of the step's input the names its row already says", () => {
    const env = run({ command: "npm run db:migrate", env: ["DB_PASSWORD"] });
    expect(stepInput(env, stepTitle(env))).toBeNull();
    const more = run({ command: "x", env: ["A", "B"], stdin: "C", timeout_s: 30 });
    expect(stepInput(more, stepTitle(more))).toEqual({ fields: [{ name: "timeout s", value: "30" }] });
    const ask = call({ tool: "mcp", name: "mcp__chord__secret_ask", input: { name: "DB_PASSWORD", why: "the migration" } });
    expect(stepInput(ask, stepTitle(ask))).toEqual({ fields: [{ name: "why", value: "the migration" }] });
  });

  it("names the secrets of Chord's own calls only", () => {
    expect(secretsNamed(run({ command: "x", env: ["A"], askpass: "B" }))).toEqual(["A", "B"]);
    expect(secretsNamed(call({ tool: "mcp", name: "mcp__other__secret_run", input: { env: ["A"] } }))).toEqual([]);
    expect(secretsNamed(call())).toEqual([]);
  });
});

it("places timed results before, inside and after runs and in an empty thread", () => {
  const render = createRawSnippet<[string]>(() => ({ render: () => "<span></span>" }));
  const results = [1, 3, 5].map(at => ({ id: String(at), at, render }));
  const run = { kind: "agent" as const, turn: 1, key: "run", at: 2, parts: [text({ at: 2 }), text({ at: 4 })] };
  const placed = placeResults([run], results, () => run.at);
  expect(placed.rows.map(row => row.key)).toEqual(["result-1", "run", "result-5"]);
  expect(placed.within.get(run.key)).toEqual([results[1]]);
  expect(placeResults([], results, () => null).rows).toHaveLength(3);
  const partial = placeResults([run], results, () => run.at, () => Infinity, true);
  expect(partial.rows).toEqual([run]);
  expect(partial.within.get(run.key)).toEqual(results.slice(1));
  const complete = placeResults([run], results, () => run.at, () => 5, false);
  expect(complete.rows.map(row => row.key)).toEqual(["result-1", "run"]);
  expect(complete.within.get(run.key)).toEqual(results.slice(1));
});

describe("what a turn did to one file", () => {
  const update = (path: string, lines: string[], start = 10, truncated = false) => ({
    path,
    kind: "update" as const,
    to: null,
    content: null,
    truncated,
    hunks: [{ oldStart: start, oldLines: 2, newStart: start, newLines: 2, lines }],
  });
  const is = (path: string) => path === "/a";

  it("numbers the lines of every call that changed it, in order", () => {
    const change = fileChangeIn(
      [
        call({ tool: "edit", changes: [update("/a", [" keep", "-old", "+new"]), update("/b", ["+other"])] }),
        call({ tool: "edit", changes: [update("/a", ["+last"], 30, true)] }),
      ],
      is,
    );
    expect(change?.truncated).toBe(true);
    expect(change?.lines.map(({ kind, text, old, new: now }) => [kind, text, old, now])).toEqual([
      ["hunk", expect.any(String), null, null],
      [expect.any(String), "keep", 10, 10],
      ["del", "old", 11, null],
      ["add", "new", null, 11],
      ["hunk", expect.any(String), null, null],
      ["add", "last", null, 30],
    ]);
  });

  it("is nothing for a call that failed or a file no call changed", () => {
    expect(fileChangeIn([call({ tool: "edit", error: true, changes: [update("/a", ["+x"])] })], is)).toBeNull();
    expect(fileChangeIn([call({ tool: "edit", changes: [update("/b", ["+x"])] })], is)).toBeNull();
  });

  it("is still there while the file holds the lines it wrote", () => {
    const change = fileChangeIn([call({ tool: "edit", changes: [update("/a", ["-old", "+new", "+"])] })], is)!;
    expect(stillThere(change, ["top", "new"])).toBe(true);
    expect(stillThere(change, ["top", "old"])).toBe(false);
  });

  it("is still there when it only took lines out and they are gone", () => {
    const change = fileChangeIn([call({ tool: "edit", changes: [update("/a", ["-old"])] })], is)!;
    expect(stillThere(change, ["top"])).toBe(true);
    expect(stillThere(change, ["old"])).toBe(false);
  });
});
