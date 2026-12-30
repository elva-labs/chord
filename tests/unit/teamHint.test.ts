import { describe, expect, it } from "vitest";
import type { Entry, Message, Part, Task, ToolCall, Turn } from "$lib/conversation.svelte";
import type { IntegratedToolKind, Team } from "$lib/core";
import { STARTERS } from "$lib/teamStarters";
import { endsAsking, onlyItsOwn, reviewTeam, turnForReview } from "$lib/teamHint";

const FOLDER = "/work/shop";
const FIVE = ["a.ts", "b.ts", "src/c.ts", "src/d.ts", "src/e.ts"];

function call(paths: string[], over: Partial<ToolCall> = {}): ToolCall {
  return {
    kind: "tool", name: "Edit", tool: "edit" as IntegratedToolKind, input: {}, inputText: "", done: true, error: false, parts: [],
    changes: paths.map((path) => ({ path, kind: "update", to: null, hunks: [], content: null, truncated: false })),
    ...over,
  } as ToolCall;
}
const said = (text: string) => ({ kind: "text", text, done: true, gap: false }) as Part;
const turn = (id: number, over: Partial<Turn> = {}) => ({ id, outcome: "done", limit: null, review: null, ...over }) as Turn;
const agent = (id: number, ...parts: Part[]): Entry => ({ kind: "agent", key: `a${id}`, turn: id, parts, at: 0 });

function conversation(over: Partial<Parameters<typeof turnForReview>[0]> = {}) {
  return {
    entries: [agent(1, call(FIVE.map((path) => `${FOLDER}/${path}`)), said("All five pages are done."))],
    turns: { 1: turn(1) },
    messages: { m: { text: "Build the pages" } as Message },
    tasks: [] as Task[],
    earlier: null,
    ...over,
  };
}
const files = (...paths: string[]) => paths.map((path) => ({ path }));

describe("the turn that brings the hint", () => {
  it("ended well with five files changed", () => {
    expect(turnForReview(conversation(), FOLDER)).toBe(1);
  });

  it("is none with four files, however often they were changed", () => {
    const four = call(FIVE.slice(0, 4));
    expect(turnForReview(conversation({ entries: [agent(1, four, four, said("Done."))] }), FOLDER)).toBeNull();
  });

  it("is only the last one", () => {
    const read = conversation();
    read.entries.push(agent(2, said("You are welcome.")));
    expect(turnForReview({ ...read, turns: { 1: turn(1), 2: turn(2) } }, FOLDER)).toBeNull();
  });

  it.each([
    ["was cut short", { outcome: "interrupted" as const }],
    ["failed", { outcome: "failed" as const }],
    ["still runs", { outcome: null }],
    ["met a limit", { limit: { window: null, resetsAt: null } }],
    ["was a notification", { notificationOnly: true as const }],
    ["was a review", { review: "the changes" }],
  ])("is none when it %s", (_, over) => {
    expect(turnForReview(conversation({ turns: { 1: turn(1, over) } }), FOLDER)).toBeNull();
  });

  it("is none while part of the conversation is unread", () => {
    expect(turnForReview(conversation({ earlier: "unread" }), FOLDER)).toBeNull();
  });

  it("is none when a call that failed is what named the files", () => {
    expect(turnForReview(conversation({ entries: [agent(1, call(FIVE, { error: true }), said("Done."))] }), FOLDER)).toBeNull();
  });

  it("counts what a subagent changed", () => {
    const helper = call([], { name: "Agent", tool: "agent", parts: [call(FIVE)] });
    expect(turnForReview(conversation({ entries: [agent(1, helper, said("Done."))] }), FOLDER)).toBe(1);
  });

  it("is none once a review shows anywhere", () => {
    const asked = conversation({ messages: { m: { text: "Now /review it" } as Message } });
    const task = conversation({ tasks: [{ description: "Code reviewer", prompt: null, role: null, nickname: null } as Task] });
    const started = conversation();
    started.entries.unshift(agent(0, call([], { name: "start", tool: "mcp", input: { prompt: "Review the change" } })));
    for (const read of [asked, task, started]) expect(turnForReview(read, FOLDER)).toBeNull();
  });

  it("is not put off by a file whose name says review", () => {
    const read = conversation();
    read.entries.unshift(agent(0, call([], { name: "Read", tool: "read", input: { path: "review.ts" } })));
    expect(turnForReview(read, FOLDER)).toBe(1);
  });

  it("is none when the answer asks", () => {
    for (const text of ["Done. Shall I commit?", "Done.\n\nWhich one next?\n\n- The first\n- The second"])
      expect(endsAsking(text)).toBe(true);
    expect(endsAsking("Why did it fail? A missing import.\n\nIt is fixed.")).toBe(false);
    const asks = conversation({ entries: [agent(1, call(FIVE), said("Done. Shall I commit?"))] });
    expect(turnForReview(asks, FOLDER)).toBeNull();
  });
});

describe("what is not committed", () => {
  it("is the conversation's own work alone", () => {
    expect(onlyItsOwn(conversation(), 1, FOLDER, files(...FIVE))).toBe(true);
    expect(onlyItsOwn(conversation(), 1, FOLDER, files(...FIVE, "notes.md"))).toBe(false);
  });

  it("takes in what an earlier turn changed", () => {
    const read = conversation();
    read.entries.unshift(agent(0, call(["notes.md"])));
    expect(onlyItsOwn(read, 1, FOLDER, files(...FIVE, "notes.md"))).toBe(true);
  });

  it("is not enough once most of it is committed", () => {
    expect(onlyItsOwn(conversation(), 1, FOLDER, files(...FIVE.slice(1)))).toBe(false);
    expect(onlyItsOwn(conversation(), 1, FOLDER, [])).toBe(false);
  });

  it("is matched on Windows", () => {
    const read = conversation({ entries: [agent(1, call(FIVE.map((path) => `C:\\shop\\${path.replaceAll("/", "\\")}`)), said("Done."))] });
    expect(onlyItsOwn(read, 1, "C:\\shop", files(...FIVE))).toBe(true);
  });
});

describe("the team it offers", () => {
  const other = (over: Partial<Team>): Team => ({ name: "Mine", members: [], gates: [{ who: "Reviewer", when: "change" }], ...over });

  it("is Solo with a review", () => {
    expect(reviewTeam([other({}), ...STARTERS])?.name).toBe("Solo with a review");
  });

  it("is else the first where the lead builds and the change is always approved", () => {
    const builds = other({ name: "Builds", build: "Developer" });
    const some = other({ name: "Some", gates: [{ who: "Reviewer", when: "change", touches: ["infra/**"] }] });
    const plan = other({ name: "Plan", gates: [{ who: "Reviewer", when: "plan" }] });
    expect(reviewTeam([builds, some, plan, other({})])?.name).toBe("Mine");
    expect(reviewTeam([builds, some, plan])).toBeNull();
  });
});
