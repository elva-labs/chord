import { describe, expect, it } from "vitest";
import type { ContinueChecks, ContinueCheckLine, Continued } from "$lib/core";
import { checkLines, stepWords, stripOf, toldLine, undoneWords } from "$lib/continuing.svelte";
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
          { kind: "runningThere", since: null, level: "warn", text: "Running on Mac mini now." },
          {
            kind: "workGoes",
            into: "worktree",
            folder: "/u/sam/chord/.worktrees/feat",
            branch: "feat",
            reuse: { how: "create" },
            level: "warn",
            text: "Into a new worktree.",
          },
          { kind: "noHarness", harness: "claude", level: "refuse", text: "Claude Code is not installed here." },
          { kind: "noAccount", account: "work", level: "refuse", text: "The account work is not here." },
          { kind: "leftOut", files: [], more: 0, level: "warn", text: "Left out." },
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
        },
      ]),
      "/u/sam/chord",
      false,
    );
    expect(shown).toEqual([expect.objectContaining({ title: "This checkout · clean", action: undefined })]);
  });

  it("puts a turn running there in the strip ahead of newer work", () => {
    const strip = stripOf(
      checks([
        { kind: "newerThere", since: 1, workAt: null, level: "warn", text: "Newer." },
        { kind: "runningThere", since: null, level: "warn", text: "Running." },
      ]),
      "Mac mini",
    );
    expect(strip).toEqual({ title: "Continue in both places.", tip: "Running.", kind: "running" });
    expect(stripOf(checks([]), "Mac mini")).toBeNull();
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
