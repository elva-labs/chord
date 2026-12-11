import { describe, expect, it } from "vitest";
import type { ContinueChecks, ContinueCheckLine, Continued } from "$lib/core";
import { checkLines, stepWords, stripOf, toldLine, undoneWords, type StepNow } from "$lib/continuing.svelte";
import { clock } from "$lib/elsewhere.svelte";
import { harnessName } from "$lib/harness.svelte";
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

function checks(lines: ContinueCheckLine[], fields: Partial<ContinueChecks> = {}): ContinueChecks {
  return {
    token: "t1",
    machineId: "d2",
    machine: "Mac mini",
    harness: "claude",
    harnessAccount: null,
    project: "/u/sam/chord",
    into: "checkout",
    places: [
      {
        into: "checkout",
        folder: "/u/sam/chord",
        branch: "feat",
        reuse: { how: "create" },
        changesHere: false,
        busy: false,
      },
    ],
    lines,
    canContinue: true,
    warned: false,
    unsure: null,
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

describe("the card's checks", () => {
  it("draws the place with its way to switch and the refusals with their way out", () => {
    const shown = checkLines(
      checks(
        [
          { kind: "runningThere", since: null, level: "warn", text: "Running on Mac mini now.", id: "x" },
          {
            kind: "workGoes",
            into: "worktree",
            folder: "/u/sam/chord/.worktrees/feat",
            branch: "feat",
            reuse: { how: "create" },
            level: "warn",
            text: "Into a new worktree.",
            id: "x",
          },
          { kind: "noHarness", harness: "claude", level: "refuse", text: "Claude Code is not installed here.", id: "x" },
          { kind: "noAccount", account: "work", level: "refuse", text: "The account work is not here.", id: "x" },
          { kind: "leftOut", files: [], more: 0, level: "warn", text: "Left out.", id: "x" },
        ],
        {
          places: [
            ...checks([]).places,
            {
              into: "worktree",
              folder: "/u/sam/chord/.worktrees/feat",
              branch: "feat",
              reuse: { how: "create" },
              changesHere: false,
              busy: false,
            },
          ],
        },
      ),
      "/u/sam/chord",
      true,
    );
    expect(shown.map((one) => [one.line.kind, one.title, one.code, one.action])).toEqual([
      ["workGoes", "New worktree: ", ".worktrees/feat", "change"],
      ["noHarness", `${harnessName("claude")} is not installed here`, undefined, "install"],
      ["noAccount", "The account work is not here", undefined, "account"],
    ]);
  });

  it("says a clean checkout is clean and offers no switch with one place", () => {
    const shown = checkLines(
      checks([
        {
          kind: "workGoes",
          into: "checkout",
          folder: "/u/sam/chord",
          branch: "feat",
          reuse: { how: "create" },
          level: "info",
          text: "Into this checkout.",
          id: "x",
        },
      ]),
      "/u/sam/chord",
      false,
    );
    expect(shown).toEqual([expect.objectContaining({ title: "This checkout · clean", action: undefined })]);
  });

  it("puts a turn running there in the strip, with the newer work after it", () => {
    const now = new Date(2026, 11, 7, 14, 35).getTime();
    const at = (h: number, m: number) => new Date(2026, 11, 7, h, m).getTime();
    const strip = stripOf(
      checks([
        { kind: "newerThere", since: at(14, 20), workAt: at(14, 12), level: "warn", text: "Newer.", id: "x" },
        { kind: "runningThere", since: at(14, 31), level: "warn", text: "Running.", id: "x" },
      ]),
      "Mac mini",
      at(14, 12),
      now,
    );
    expect(strip?.title).toBe("Continue in both places.");
    expect(strip?.kind).toBe("running");
    expect(strip?.tip).toBe(
      `Mac mini started its turn 4 minutes ago. Continuing here runs it in two places: what Mac mini does after ${clock(at(14, 12))} stays on Mac mini, kept on a branch of its own. Mac mini changed files at ${clock(at(14, 20))} that have not reached the account. The work here is from ${clock(at(14, 12))}.`,
    );
    expect(stripOf(checks([]), "Mac mini")).toBeNull();
  });

  it("says a machine cut off mid-turn from the times the checks give", () => {
    const at = (h: number, m: number) => new Date(2026, 11, 7, h, m).getTime();
    const strip = stripOf(
      checks([{ kind: "cutOff", at: at(14, 20), workAt: at(14, 12), level: "warn", text: "Cut off.", id: "x" }]),
      "Mac mini",
    );
    expect(strip).toEqual({
      title: "Newer work is still on Mac mini.",
      tip: `Mac mini went to sleep or quit during a turn at ${clock(at(14, 20))}. The work here is from ${clock(at(14, 12))}. What it did after that is still on Mac mini.`,
      kind: "newer",
    });
  });

  it("says what placing the conversation costs, read once it came", () => {
    const shown = checkLines(
      checks([
        { kind: "placing", harness: "codex", level: "warn", text: "Codex here deletes its copy.", id: "x" },
        { kind: "placing", harness: "codex", level: "refuse", text: "Codex here cannot.", id: "y" },
      ]),
      "/u/sam/chord",
      false,
    );
    expect(shown.map((one) => one.title)).toEqual([
      `Continuing loses what ${harnessName("codex")} here kept of it`,
      `${harnessName("codex")} here cannot take it in`,
    ]);
  });

  it("names the branch this checkout's changes go to on its line", () => {
    const shown = checkLines(
      checks([{ kind: "keepsChanges", name: "chord/kept/main-studio-20261207-1412", level: "info", text: "Kept.", id: "x" }]),
      "/u/sam/chord",
      false,
    );
    expect(shown).toEqual([
      expect.objectContaining({
        title: "This checkout's own changes go to ",
        code: "chord/kept/main-studio-20261207-1412",
        after: " first",
      }),
    ]);
  });

  it("titles what stops its agent taking the conversation here", () => {
    const text = "Quit Antigravity CLI on this machine first.";
    const shown = checkLines(
      checks([{ kind: "notReadyHere", harness: "antigravity", level: "refuse", text, id: "x" }]),
      "/u/sam/chord",
      false,
    );
    expect(shown).toEqual([
      expect.objectContaining({
        title: `${harnessName("antigravity")} cannot take its conversation here yet`,
        line: expect.objectContaining({ text }),
      }),
    ]);
  });
});

describe("the run's words", () => {
  it("says each step as it stands, and a fetch from the remote", () => {
    expect(stepWords("commits", { state: "fetching", count: null, remote: "origin" }, "claude").text).toBe(
      "Fetching from origin",
    );
    expect(stepWords("commits", { state: "done", count: 2, remote: null }, "claude").text).toBe("2 commits ready");
    expect(stepWords("starting", { state: "waiting", count: null, remote: null }, "claude").text).toBe(
      `Starting ${harnessName("claude")}`,
    );
  });

  it("says a step being undone, undone, failed or cancelled as such", () => {
    const words = (state: StepNow["state"]) => stepWords("files", { state, count: null, remote: null }, "claude").text;
    expect(words("undoing")).toBe("Taking the files back out");
    expect(words("undone")).toBe("Files taken back out");
    expect(words("failed")).toBe("Could not place the files");
    expect(words("cancelled")).toBe("Cancelled before the files");
    expect(stepWords("conversation", { state: "undoing", count: null, remote: null }, "claude").text).not.toMatch(
      /^Fetching/,
    );
  });

  it("shows the commit and the files coming", () => {
    const coming = { head: "4c1e9a2f0011", branch: "storage-meter", files: 3 };
    const commits = stepWords("commits", { state: "done", count: 2, remote: null }, "claude", coming);
    expect(commits).toEqual({ text: "2 commits ready", value: "4c1e9a2", tip: "On branch storage-meter." });
    expect(stepWords("files", { state: "started", count: null, remote: null }, "claude", coming).text).toBe(
      "Placing 3 files",
    );
  });

  it("names the branch the checkout is back on, or what could not be undone", () => {
    expect(undoneWords(null, { backOn: "main", into: "checkout" })).toBe(
      "What it did here was undone. This checkout is back on main.",
    );
    expect(undoneWords(null, { backOn: "main", into: "worktree" })).toContain("new worktree removed");
    expect(undoneWords("the conversation", { backOn: "main", into: "checkout" })).toBe(
      "Not all of it could be undone: the conversation.",
    );
  });
});
