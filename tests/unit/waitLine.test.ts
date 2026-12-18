import { describe, expect, it } from "vitest";
import { waitLine } from "$lib/thread";
import type { ToolCall } from "$lib/conversation.svelte";
import lines from "../fixtures/wait-lines.json";

type Asked = Parameters<typeof waitLine>[0];

interface Case {
  question?: string;
  tool?: string;
  kind?: string | null;
  plan?: boolean;
  input?: unknown;
  path?: string;
  page?: string;
  line: string | null;
}

function askedOf(one: Case): Asked {
  if (one.question !== undefined)
    return { type: "questionAsked", request: "q", call: null, parent: null, questions: [{ question: one.question }] } as Asked;
  return {
    type: "permissionAsked",
    request: "p",
    call: null,
    parent: null,
    tool: one.tool,
    input: one.input,
    truncated: false,
    description: null,
    path: one.path ?? null,
    readsOnly: false,
    choices: [],
    ...(one.page === undefined ? {} : { page: one.page }),
  } as Asked;
}

describe("what a session waits for, in one line", () => {
  it.each(lines as Case[])("is $line", (one) => {
    const call = one.kind == null && !one.plan ? null : ({ tool: one.kind ?? "other", plan: one.plan === true } as ToolCall);
    expect(waitLine(askedOf(one), call, "/work/chord")).toBe(one.line);
  });

  it("keeps the start of a long one, never half a character", () => {
    const line = waitLine(askedOf({ question: `a${"🦀".repeat(5000)}`, line: null }), null, "/work/chord")!;
    expect(line.length).toBeLessThanOrEqual(500);
    expect(line.endsWith("🦀…")).toBe(true);
  });
});
