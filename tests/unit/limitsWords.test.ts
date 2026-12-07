import { describe, expect, it } from "vitest";
import { madeUp } from "../madeUpHarness";
import { describeHarnesses } from "$lib/harness.svelte";
import type { HarnessId, LimitsFailure, LimitsState } from "$lib/core";
import { failureShort, failureWords, nextWords, noPlanWords, said, waitWords, type Names } from "$lib/limitsWords";

const NOW = new Date(2026, 10, 17, 14, 20, 0).getTime();
const SECONDS = Math.floor(NOW / 1000);

const CLAUDE: Names = { product: "Claude Code", binary: "claude" };
const CODEX: Names = { product: "Codex", binary: "codex" };
const AGY: Names = { product: "Antigravity CLI", binary: "agy" };
const AGY_ID = "antigravity" as HarnessId;

function failed(kind: LimitsFailure["kind"], words?: string): LimitsFailure {
  return (kind === "failed" ? { kind, words, at: SECONDS } : { kind, at: SECONDS }) as LimitsFailure;
}

function state(over: Partial<LimitsState> = {}): LimitsState {
  return { reading: false, failure: null, nextReadAt: null, refreshAt: null, waits: null, ...over };
}

describe("the words for each failure", () => {
  it("say each kind for Codex as the mockup words it", () => {
    const words = (kind: LimitsFailure["kind"], words?: string) =>
      failureWords("codex", CODEX, failed(kind, words), "~/.codex-work");
    expect(words("signedOut")).toBe("This account is not signed in to Codex. Run codex login in a terminal and sign in.");
    expect(words("noFolder")).toBe("Nobody has signed in to Codex with this account yet. Its folder, ~/.codex-work, is not there.");
    expect(words("missing")).toBe("Codex was not found. Chord looks for codex on the PATH your login shell sets up.");
    expect(words("unknown")).toBe(
      "Codex answered in a way this version of Chord does not read, likely after an update of codex. A newer Chord should read it.",
    );
    expect(words("late")).toBe("Codex did not answer in time.");
    expect(words("failed", "Overloaded")).toBe("Codex could not read the usage: Overloaded.");
    expect(words("failed")).toBe("Codex could not read the usage.");
  });

  it("say Claude Code's own kinds: no plan limits rather than signed out, and too old", () => {
    expect(failureWords("claude-code", CLAUDE, failed("noPlan"), null)).toBe(
      "This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has Claude Code with no login; sign in with /login to see a plan's.",
    );
    expect(failureWords("claude-code", CLAUDE, failed("tooOld"), null)).toBe(
      "This Claude Code cannot report its usage. Update Claude Code to see it here.",
    );
    expect(failureWords("claude-code", CLAUDE, failed("failed", "Overloaded."), null)).toBe(
      "Claude Code could not read the usage: Overloaded.",
    );
  });

  it("say Antigravity CLI is not signed in and how to sign in, and why it waits for a turn", () => {
    expect(failureWords(AGY_ID, AGY, failed("signedOut"), null)).toBe(
      "Antigravity CLI is not signed in. Run agy in a terminal to sign in.",
    );
    expect(failureWords(AGY_ID, AGY, failed("noPlan"), null)).toBe(
      "This account has no plan limits to show. A login with an API key or a cloud provider has none. Run agy in a terminal to sign in.",
    );
    expect(failureWords(AGY_ID, AGY, failed("noFolder"), "~/.gemini")).toBe(
      "Nobody has signed in to Antigravity CLI with this account yet. Its folder, ~/.gemini, is not there.",
    );
    expect(waitWords(AGY_ID)).toBe(
      "Not read yet. Chord reads it once a session of this account finishes a turn, since reading it without a sign-in opens a Google sign-in page.",
    );
  });

  it("say each kind in short for the bar's hover", () => {
    expect(failureShort(CODEX, failed("signedOut"))).toBe("not signed in to Codex");
    expect(failureShort(CODEX, failed("missing"))).toBe("codex was not found");
    expect(failureShort(CLAUDE, failed("noPlan"))).toBe("no plan limits to show");
    expect(failureShort(CLAUDE, failed("late"))).toBe("Claude Code did not answer in time");
  });

  it("hold no long dash anywhere", () => {
    const kinds: LimitsFailure["kind"][] = ["signedOut", "noPlan", "noFolder", "missing", "tooOld", "unknown", "late", "failed"];
    for (const [agent, names] of [
      ["claude-code", CLAUDE],
      ["codex", CODEX],
      [AGY_ID, AGY],
    ] as [HarnessId, Names][])
      for (const kind of kinds) {
        expect(failureWords(agent, names, failed(kind, "x"), "~/.x")).not.toMatch(/[–—]/);
        expect(failureShort(names, failed(kind))).not.toMatch(/[–—]/);
      }
  });
});

describe("what Chord does next", () => {
  it("tries again when the back-off ends, with the time of day after a passing failure", () => {
    const next = SECONDS + 8 * 60;
    expect(nextWords(state({ failure: failed("signedOut"), nextReadAt: next }), NOW)).toBe("Tries again in 8 min");
    expect(nextWords(state({ failure: failed("late"), nextReadAt: SECONDS + 4 * 60 }), NOW)).toMatch(
      /^Tries again in 4 min, at /,
    );
    expect(nextWords(state({ failure: failed("unknown"), nextReadAt: SECONDS + 3600 }), NOW)).toBe("Tries again in 1 h");
    // Past due, the next minute's question reads.
    expect(nextWords(state({ failure: failed("signedOut"), nextReadAt: SECONDS - 60 }), NOW)).toBe("Tries again in 1 min");
    expect(nextWords(state(), NOW)).toBe("");
    // Beside figures that stand, the wait alone.
    expect(nextWords(state({ failure: failed("late"), nextReadAt: SECONDS + 60 }), NOW, true)).toBe("Tries again in 1 min");
  });

  it("reads after a turn where a read waits on one", () => {
    expect(nextWords(state({ waits: "turn" }), NOW)).toBe("Read after the first finished turn");
    expect(nextWords(state({ waits: "turn", failure: failed("signedOut") }), NOW)).toBe(
      "Reads again after a session of this account finishes a turn",
    );
  });
});

describe("what the bar and the popover say", () => {
  it("say nothing where the machine told no state", () => {
    expect(said("codex", CODEX, null, false, null, NOW)).toEqual({
      mark: null,
      why: null,
      next: "",
      failed: false,
      refresh: false,
    });
  });

  it("put a quiet mark on the bar where there are no figures, the reason in the popover, and offer Refresh", () => {
    const told = said("codex", CODEX, state({ failure: failed("signedOut"), nextReadAt: SECONDS + 16 * 60 }), false, null, NOW);
    expect(told.mark).toBe("Usage not read: not signed in to Codex");
    expect(told.why).toBe("This account is not signed in to Codex. Run codex login in a terminal and sign in.");
    expect(told.next).toBe("Tries again in 16 min");
    expect(told.refresh).toBe(true);
  });

  it("offer no Refresh for Antigravity CLI before its first turn or after a sign-out answer", () => {
    const first = said(AGY_ID, AGY, state({ waits: "turn" }), false, null, NOW);
    expect(first.mark).toBe("Read after the first finished turn");
    expect(first.why).toBe(waitWords(AGY_ID));
    expect(first.refresh).toBe(false);
    const out = said(AGY_ID, AGY, state({ waits: "turn", failure: failed("signedOut") }), false, null, NOW);
    expect(out.mark).toBe("Usage not read: not signed in to Antigravity CLI");
    expect(out.refresh).toBe(false);
  });

  it("say the newer read failed under figures that stand, with no mark", () => {
    const told = said("claude-code", CLAUDE, state({ failure: failed("late"), nextReadAt: SECONDS + 60 }), true, null, NOW);
    expect(told.mark).toBeNull();
    expect(told.failed).toBe(true);
    expect(told.why).toBe("The newer read failed: Claude Code did not answer in time.");
    const signedOut = said("codex", CODEX, state({ failure: failed("signedOut") }), true, null, NOW);
    expect(signedOut.why).toBe(
      "The newer read failed: this account is not signed in to Codex. Run codex login in a terminal and sign in.",
    );
  });

  it("say no plan limits as a state, not a failure: no retry to wait for, Refresh offered", () => {
    const none = said("claude-code", CLAUDE, state({ failure: failed("noPlan"), nextReadAt: SECONDS + 3600 }), false, null, NOW);
    expect(none).toEqual({
      mark: "No plan limits to show",
      why: "This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has Claude Code with no login; sign in with /login to see a plan's.",
      next: "",
      failed: false,
      refresh: true,
    });
    const beside = said("claude-code", CLAUDE, state({ failure: failed("noPlan") }), true, null, NOW);
    expect(beside.mark).toBeNull();
    expect(beside.failed).toBe(false);
  });

  it("say nothing beside fresh figures but offer Refresh", () => {
    const told = said("claude-code", CLAUDE, state(), true, null, NOW);
    expect(told).toEqual({ mark: null, why: null, next: "", failed: false, refresh: true });
  });
});

it("takes sign-in words from a description without knowing its id", () => {
  const harness = madeUp("contract-sign-in-words");
  harness.signIn.hint = "Sign in to {product} using {binary}.";
  harness.signIn.noPlan = "{product} has no plan. Use {binary}.";
  harness.signIn.page = "the account's sign-in page";
  describeHarnesses([harness]);
  const names = { product: "Displayed product", binary: "displayed-cli" };
  expect(failureWords(harness.id, names, failed("signedOut"), null)).toBe("Sign in to Displayed product using displayed-cli.");
  expect(failureWords(harness.id, names, failed("noPlan"), null)).toBe("Displayed product has no plan. Use displayed-cli.");
  expect(waitWords(harness.id)).toContain("opens the account's sign-in page.");
});

it("gives generic no-plan guidance without assuming a harness command", () => {
  const harness = madeUp("generic-plan-words");
  describeHarnesses([harness]);
  const expected = "This account has no plan limits to show. A login with an API key or a cloud provider has none.";
  expect(noPlanWords(CLAUDE)).toBe(expected);
  expect(noPlanWords(CLAUDE, "undescribed-plan-words")).toBe(expected);
  expect(noPlanWords(CLAUDE, harness.id)).toBe(expected);
});
