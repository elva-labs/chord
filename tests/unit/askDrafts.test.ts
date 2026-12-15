import { beforeEach, describe, expect, it } from "vitest";
import { dropDraft, keepDraft, keptDraft, KEEP } from "$lib/askDrafts";
import type { IntegratedQuestion } from "$lib/core";

// What the user gave a question before sending it, kept by conversation
// and request in the window's storage.

const question = (secret = false): IntegratedQuestion => ({
  header: null,
  question: "Which?",
  options: [{ label: "A", description: null }],
  multiple: false,
  secret,
  other: true,
  optional: false,
});

beforeEach(() => localStorage.clear());

describe("a question's draft", () => {
  it("is read back by conversation and request, and goes when dropped", () => {
    keepDraft("c1", "q1", { picked: [["A"]], own: [""] }, [question()]);
    expect(keptDraft("c1", "q1")).toEqual({ picked: [["A"]], own: [""] });
    expect(keptDraft("c2", "q1")).toBeNull();
    dropDraft("c1", "q1");
    expect(keptDraft("c1", "q1")).toBeNull();
  });

  it("keeps the newest drafts only", () => {
    for (let at = 0; at <= KEEP; at++) keepDraft("c1", `q${at}`, { picked: [[]], own: [`${at}`] }, [question()]);
    expect(keptDraft("c1", "q0")).toBeNull();
    expect(keptDraft("c1", `q${KEEP}`)).toEqual({ picked: [[]], own: [`${KEEP}`] });
  });

  it("reads storage that holds something else as none", () => {
    localStorage.setItem("chord.askDrafts", "[1,2]");
    expect(keptDraft("c1", "q1")).toBeNull();
    keepDraft("c1", "q1", { picked: [[]], own: ["x"] }, [question(true)]);
    expect(keptDraft("c1", "q1")).toEqual({ picked: [[]], own: [""] });
  });
});
