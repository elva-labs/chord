import { describe, expect, it } from "vitest";
import { decided, explanation, provenance } from "$lib/permissionRules";

it("explains that Plan blocks a write", () => {
  expect(explanation({ mode: "plan", rule: "readOnly", outcome: "refused", targets: ["retry.ts"], elapsedMs: 1 }))
    .toContain("Plan blocks changes");
});

describe("a reviewed command", () => {
  const review = { route: "opencode", account: null, model: "ollama/qwen3-coder", reason: "Reads the test script.", cached: false } as const;
  const decision = { mode: "auto", rule: "unknown", outcome: "allowed", targets: [], elapsedMs: 640, review } as const;
  const read = (change: object) => ({ ...decision, targets: [], ...change });

  it("names the model that decided in place of the rule", () => {
    expect(decided(read({}))).toBe("allowed · qwen3-coder");
    expect(decided(read({ review: undefined }))).toBe("allowed · effects are uncertain");
    expect(explanation(read({}))).toBe("Reads the test script.");
  });

  it("does not read as refused where it was left to the user", () => {
    expect(decided(read({ outcome: "asked" }))).toBe("asked you · qwen3-coder");
  });

  it("says what the review took, or that nothing said", () => {
    expect(provenance(read({}))).toContain("ollama/qwen3-coder · 640 ms · Usage not reported");
    expect(provenance(read({ review: { ...review, usage: { input: 0, output: 21, total: 21 } } }))).toContain("0 in, 21 out tokens");
    expect(provenance(read({ review: { ...review, usage: { total: 430 } } }))).toContain("430 tokens");
    expect(provenance(read({ review: { ...review, cached: true } }))).toMatch(/Verdict from earlier this turn · No model call$/);
  });
});
