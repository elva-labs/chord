import { describe, expect, it } from "vitest";
import { dayName } from "../../src/lib/thread";
import type { ContinueCheck, ContinueCheckLine, Continued, ElsewhereSession } from "$lib/core";
import { arrivedTip, cannotAskWords, partWords, questionOf, toldLine, unansweredWords } from "$lib/moveWords";
import { clock } from "$lib/elsewhere.svelte";
import { CONTINUED_HEAD, spoken } from "$lib/instructions";

function continued(fields: Partial<Continued> = {}): Continued {
  return {
    token: "t1",
    harness: "claude",
    harnessAccount: null,
    placed: { conversation: {}, session: "abc", receipt: {} },
    folder: "/u/sam/chord",
    project: "/u/sam/chord",
    checkout: "/u/sam/chord",
    worktree: false,
    branch: "storage-meter",
    head: "4c1e9a2f00112233",
    kept: null,
    machineId: "d2",
    machine: "Mac mini",
    unpushed: 2,
    changed: 3,
    workAt: null,
    leftOut: [],
    leftOutMore: 0,
    workNotCarried: null,
    fromPlatform: "macos",
    projectRootThere: "/Users/sam/chord",
    ...fields,
  };
}

describe("the line told to the agent", () => {
  it("names where it moved, what came, and where paths start", () => {
    const line = toldLine(continued(), "Studio MacBook");
    expect(line).toBe(
      `${CONTINUED_HEAD}Studio MacBook, moved from Mac mini. With it came the conversation, branch storage-meter at 4c1e9a2 with 2 commits not pushed, and 3 files not committed. Paths in the project now start at /u/sam/chord; anything outside the project may differ.`,
    );
    expect(line).not.toContain("\n");
  });

  it("names only what came and says what was left out", () => {
    const line = toldLine(
      continued({
        unpushed: 0,
        changed: 0,
        leftOut: [{ path: "data/fixtures.bin", reason: "tooLarge", size: 48_000_000 }],
        leftOutMore: 2,
      }),
      "Studio MacBook",
    );
    expect(line).toContain("With it came the conversation and branch storage-meter at 4c1e9a2.");
    expect(line).toMatch(/Left out: data\/fixtures\.bin, \d+(\.\d+)? MB and 2 more\./);
  });

  it("says work that did not come goes on from the remote's branch, in the worktree", () => {
    const line = toldLine(
      continued({ workNotCarried: "tooLarge", worktree: true, checkout: "/u/sam/chord/.worktrees/storage-meter" }),
      "Studio MacBook",
    );
    expect(line).toContain("With it came the conversation.");
    expect(line).toContain("Its work did not come; it goes on from branch storage-meter as the remote has it.");
    expect(line).toContain("Paths in the project now start at /u/sam/chord/.worktrees/storage-meter;");
  });

  it("is taken out of the first message and shown apart from the user's words", () => {
    const line = toldLine(continued(), "Studio MacBook");
    const said = spoken(`${line}\n\nNow the full state.`, true);
    expect(said.text).toBe("Now the full state.");
    expect(said.continued).toMatch(/^This session continued on Studio MacBook, moved from Mac mini\./);
    // Another's message is left as it is.
    expect(spoken(`${line}\n\nNow the full state.`, false).continued).toBeUndefined();
  });
});

function one(fields: Partial<ElsewhereSession> = {}): ElsewhereSession {
  return {
    token: "t1",
    project: "p",
    title: "Tide times",
    harness: "claude-code",
    harnessAccount: null,
    started: null,
    lastTurn: new Date(2026, 0, 5, 14, 20).getTime(),
    machineId: "d2",
    machine: "Juniper",
    turn: "idle",
    turnAt: null,
    work: null,
    workAt: null,
    worktree: null,
    notes: { brief: null, notes: [], items: [] },
    ...fields,
  };
}

const at = (line: ContinueCheck, level: ContinueCheckLine["level"] = "warn"): ContinueCheckLine => ({
  ...line,
  level,
  text: "The core's sentence.",
  id: line.kind,
});
const none = new Set<string>();

describe("the questions before a move", () => {
  it("asks nothing where the work only goes to a place of its own or the versions differ", () => {
    const lines = [
      at({ kind: "version", from: "2.1", here: "2.0" }),
      at({ kind: "acrossSystems", from: "macos", to: "linux" }),
      at({ kind: "checkoutBusy" }),
      at({ kind: "keepsChanges", name: "chord/kept/a" }, "info"),
    ];
    for (const stage of ["sends", "held", "copy"] as const) expect(questionOf(lines, one(), none, stage)).toBeNull();
  });

  it("leaves what a reachable machine has yet to send to it, and asks once it has let go", () => {
    const lines = [at({ kind: "noConversation" }, "refuse"), at({ kind: "workNotCarried", why: "none" })];
    expect(questionOf(lines, one(), none, "sends")).toBeNull();
    expect(questionOf(lines, one(), none, "held")).toMatchObject({
      text: "Its conversation has not reached your account, so it stays on Juniper.",
      way: null,
    });
  });

  it("names the one file that stays behind, and lists several in the tip", () => {
    const file = { path: "media/harbour-flyover.mov", reason: "tooLarge", size: 5e7 } as never;
    const single = questionOf([at({ kind: "leftOut", files: [file], more: 0 })], one(), none, "sends")!;
    expect(single.text).toBe("harbour-flyover.mov is too large to move and stays on Juniper.");
    expect(single.way?.label).toBe("Move without it");
    const several = questionOf([at({ kind: "leftOut", files: [file, file], more: 3 })], one(), none, "sends")!;
    expect(several.text).toBe("5 files cannot move and stay on Juniper.");
    expect(several.tip).toContain("media/harbour-flyover.mov");
    expect(questionOf([at({ kind: "leftOut", files: [file], more: 0 })], one(), new Set(["leftOut"]), "sends")).toBeNull();
  });

  it("offers another account or signing in where its account is missing", () => {
    const asked = questionOf([at({ kind: "noAccount", account: "Side projects" }, "refuse")], one(), none, "sends", () => "Personal")!;
    expect(asked.text).toContain("Side projects, is not on this machine.");
    expect(asked).toMatchObject({ other: "Personal", way: { kind: "account" }, missing: { harness: "claude-code", account: "Side projects" } });
  });

  it("puts what cannot be passed ahead of what can", () => {
    const lines = [at({ kind: "workNotCarried", why: "tooLarge" }), at({ kind: "noHarness", harness: "codex" }, "refuse")];
    expect(questionOf(lines, one(), none, "sends")?.way?.kind).toBe("install");
  });

  it("says how far the copy goes for a machine cut off in a turn", () => {
    const asked = questionOf([at({ kind: "cutOff", at: null, workAt: null })], one({ turn: "cutOff" }), none, "copy")!;
    expect(asked.text).toBe(`Juniper fell asleep during a turn, so this goes on from ${dayName(one().lastTurn!)} ${clock(one().lastTurn!)}.`);
    expect(asked.way?.label).toBe("Move here");
  });

  it("offers its notes only where it kept some", () => {
    const line = [at({ kind: "cannotCarry", harness: "gemini-cli" }, "refuse")];
    expect(questionOf(line, one(), none, "sends")?.way).toBeNull();
    const kept = { brief: "Tides", notes: [], items: [] } as never;
    expect(questionOf(line, one({ notes: kept }), none, "sends")?.way?.kind).toBe("notes");
  });
});

describe("the words of a move", () => {
  it("says the bytes that came in the unit of the whole", () => {
    const mb = 1024 * 1024;
    expect(partWords(6 * mb, 18 * mb)).toBe("6 of 18 MB");
    expect(partWords(300 * 1024, 18 * mb)).toBe("300 KB of 18 MB");
  });

  it("says what to do to find out where a session going back is", () => {
    const signedIn = { loaded: true, unreadable: false, signedIn: true, signInRanOut: false, signedOutEverywhere: null, sync: { state: "running" } } as const;
    const off = { ...signedIn, sync: { state: "off" } } as const;
    const signedOut = { ...off, signedIn: false };
    const waits = (overview: Parameters<typeof cannotAskWords>[1]) => [cannotAskWords("signedOut", overview), unansweredWords("Offline.", overview)];
    expect(waits(signedOut)).toEqual([
      "Sign in to your account to find out.",
      "Your account has not answered yet, and is asked again once you sign in. Offline.",
    ]);
    expect(waits({ ...off, signInRanOut: true })).toEqual([
      "Sign in to your account again to find out.",
      "Your account has not answered yet, and is asked again once you sign in again. Offline.",
    ]);
    // Signed in without syncing, or not known yet as Chord starts.
    for (const overview of [off, { ...signedOut, loaded: false }])
      expect(waits(overview)).toEqual([
        "Chord finds out once this machine syncs with your account.",
        "Your account has not answered yet, and is asked again once this machine syncs with it. Offline.",
      ]);
    expect(unansweredWords("Offline.", signedIn)).toBe("Your account has not answered yet, and is asked again until it does. Offline.");
    expect(cannotAskWords("otherAccount", signedIn)).toBe("Sign in to the account it moved here in to find out.");
    expect(cannotAskWords("deleted", signedOut)).toBe("The account it moved here in was deleted, so Chord cannot find out.");
  });

  it("says where the work is once it arrived", () => {
    expect(arrivedTip({ checkout: "/w/tides", worktree: true, branch: "tides", kept: null })).toBe(
      "Its work is in a new worktree, /w/tides, on tides.",
    );
  });
});
