import { describe, expect, it } from "vitest";
import type { ChangedFile, IntegratedEventBody, ReviewTargets } from "$lib/core";
import { Conversation } from "$lib/conversation.svelte";
import { lastWords } from "$lib/integrated.svelte";
import { asksToReview } from "$lib/slash";
import { nowDoing } from "$lib/thread";
import {
  branchRows,
  cardTarget,
  commitRows,
  customTarget,
  firstOn,
  fixMessage,
  foundNothing,
  priorityMarks,
  REVIEW_DONE,
  reviewedChanges,
  reviewingSaid,
  stepMark,
  tagPriorities,
  targetRows,
} from "$lib/review";

const NOW = 1_800_000_000_000;
const SECONDS = NOW / 1000;

const changed = (path: string, add: number, del: number): ChangedFile =>
  ({ path, status: "M", add, del, binary: false }) as ChangedFile;

const FEATURE: ReviewTargets = {
  branch: "invoice-csv",
  defaultBranch: "main",
  branches: [
    { name: "main", ahead: 3 },
    { name: "release/2.4", ahead: 11 },
    { name: "date-picker-tz", ahead: 1 },
  ],
  commits: [
    { sha: "4e1a9c2b7d0f", subject: "Write filtered invoice rows as CSV", time: SECONDS - 22 * 60 },
    { sha: "b07d3f1a2c4e", subject: "Add the export button", time: SECONDS - 3600 },
  ],
};

const ON_MAIN: ReviewTargets = {
  branch: "main",
  defaultBranch: "main",
  branches: [{ name: "release/2.4", ahead: 0 }],
  commits: [{ sha: "9c52e80d1f3b", subject: "Merge the export", time: SECONDS - 60 }],
};

describe("the review picker's targets", () => {
  it("say what each holds, from the files not committed and the branch", () => {
    const rows = targetRows([changed("a.ts", 100, 30), changed("b.ts", 20, 1)], FEATURE, "Codex");
    expect(rows.map((row) => [row.id, row.name, row.about, row.off, row.next])).toEqual([
      ["uncommitted", "Uncommitted changes", "Staged, unstaged and untracked files", false, false],
      ["base", "Against a base branch", "invoice-csv against main, by default", false, true],
      ["commit", "A commit", "One of the recent commits on invoice-csv", false, true],
      ["custom", "Custom instructions", "Say what Codex should look at", false, true],
    ]);
    expect(rows[0].files).toEqual({ count: 2, add: 120, del: 31 });
    expect(rows[1].commits).toBe(3);
    expect(firstOn(rows)).toBe(0);
  });

  it("grey out what holds nothing, saying why, and the mark starts on the first that has something", () => {
    const rows = targetRows([], ON_MAIN, "Codex");
    expect(rows.map((row) => [row.id, row.about, row.off])).toEqual([
      ["uncommitted", "Nothing uncommitted", true],
      ["base", "On main, the default branch", true],
      ["commit", "One of the recent commits on main", false],
      ["custom", "Say what Codex should look at", false],
    ]);
    expect(rows[0].files).toBeNull();
    expect(firstOn(rows)).toBe(2);
    // The arrows pass over what is off, round the ends.
    expect(stepMark(rows, 2, 1)).toBe(3);
    expect(stepMark(rows, 3, 1)).toBe(2);
    expect(stepMark(rows, 2, -1)).toBe(3);
  });

  it("offer a base branch on a detached head, against the branches there are", () => {
    const detached: ReviewTargets = { ...FEATURE, branch: null };
    const rows = targetRows([], detached, "Codex");
    expect(rows.slice(1, 3).map((row) => [row.id, row.about, row.off])).toEqual([
      ["base", "HEAD against main, by default", false],
      ["commit", "One of the recent commits", false],
    ]);
    expect(rows[1].commits).toBe(3);
    expect(branchRows(detached, "")[0].about).toBe("HEAD has 3 commits on top of it");
    // With no default branch among them, against one the user picks.
    const noDefault = targetRows([], { ...detached, defaultBranch: null }, "Codex");
    expect(noDefault[1].about).toBe("HEAD against a branch you pick");
  });

  it("say there are no commits yet in a repository with none, whatever its branch is called", () => {
    const unborn: ReviewTargets = { branch: null, defaultBranch: null, branches: [], commits: [] };
    for (const targets of [unborn, { ...unborn, branch: "main", defaultBranch: "main" }]) {
      const rows = targetRows([changed("a.ts", 1, 0)], targets, "Codex");
      expect(rows.map((row) => [row.id, row.about, row.off])).toEqual([
        ["uncommitted", "Staged, unstaged and untracked files", false],
        ["base", "No commits yet", true],
        ["commit", "No commits yet", true],
        ["custom", "Say what Codex should look at", false],
      ]);
    }
  });

  it("say there is no other branch where the only one is checked out", () => {
    const alone: ReviewTargets = { ...ON_MAIN, branch: "topic", defaultBranch: null, branches: [] };
    expect(targetRows([], alone, "Codex")[1]).toMatchObject({ about: "No other branch to compare with", off: true });
  });

  it("hold nothing back while git is still read", () => {
    const rows = targetRows(null, null, "Codex");
    expect(rows.every((row) => !row.off)).toBe(true);
    expect(rows[0].files).toBeNull();
  });

  it("list the branches with what the current one has on top, narrowed by what is typed", () => {
    expect(branchRows(FEATURE, "").map((row) => [row.name, row.isDefault, row.about])).toEqual([
      ["main", true, "invoice-csv has 3 commits on top of it"],
      ["release/2.4", false, "invoice-csv has 11 commits on top of it"],
      ["date-picker-tz", false, "invoice-csv has 1 commit on top of it"],
    ]);
    expect(branchRows(FEATURE, "REL").map((row) => row.name)).toEqual(["release/2.4"]);
    expect(branchRows(ON_MAIN, "")[0].about).toBe("main has nothing on top of it");
  });

  it("list the commits by short hash and age, narrowed by hash or subject", () => {
    expect(commitRows(FEATURE, "", NOW).map((row) => [row.short, row.subject, row.age])).toEqual([
      ["4e1a9c2", "Write filtered invoice rows as CSV", "22m ago"],
      ["b07d3f1", "Add the export button", "1h ago"],
    ]);
    expect(commitRows(FEATURE, "b07", NOW).map((row) => row.short)).toEqual(["b07d3f1"]);
    expect(commitRows(FEATURE, "button", NOW).map((row) => row.short)).toEqual(["b07d3f1"]);
    expect(commitRows(FEATURE, "d3f", NOW)).toEqual([]);
  });

  it("take words after the command as custom instructions", () => {
    expect(customTarget("  check the escaping ")).toEqual({ type: "custom", instructions: "check the escaping" });
    expect(customTarget("   ")).toBeNull();
  });

  it("are offered only for an agent that reviews when asked", () => {
    expect(asksToReview("review", "codex")).toBe(true);
    expect(asksToReview("review", "claude-code")).toBe(false);
    expect(asksToReview("compact", "codex")).toBe(false);
  });
});

describe("a review done", () => {
  it("found nothing when it names no finding: no priority mark and no item of a list", () => {
    expect(foundNothing("No issues found. The commit quotes fields that need it.")).toBe(true);
    expect(foundNothing("Two things:\n\n- [P1] Names with commas break the row")).toBe(false);
    expect(foundNothing("[P2] Dates use the browser's time zone")).toBe(false);
    expect(foundNothing("Findings:\n1. The export is built in memory")).toBe(false);
  });

  it("asks to fix what it found, naming what it looked at, and heads its card by a commit's hash alone", () => {
    expect(fixMessage()).toBe("Fix the issues the review found.");
    expect(fixMessage("current changes")).toBe("Fix the issues the review of current changes found.");
    expect(fixMessage("changes against 'main'")).toBe("Fix the issues the review of changes against 'main' found.");
    expect(fixMessage("commit 4e1a9c2: Write rows")).toBe("Fix the issues the review of commit 4e1a9c2 found.");
    // The user's own words are not repeated back.
    expect(fixMessage("Check that the CSV escapes commas")).toBe("Fix the issues the review found.");
    expect(cardTarget("commit 4e1a9c2: Write rows")).toBe("commit 4e1a9c2");
    expect(cardTarget("uncommitted changes")).toBe("uncommitted changes");
    expect(reviewingSaid("uncommitted changes")).toBe("Reviewing uncommitted changes");
  });

  it("shows the changes it looked at, from the target asked for where the window asked", () => {
    expect(reviewedChanges({ type: "uncommittedChanges" }, "anything")).toEqual({ type: "uncommitted" });
    expect(reviewedChanges({ type: "baseBranch", branch: "release/2.4" }, "changes against 'main'")).toEqual({
      type: "base",
      branch: "release/2.4",
    });
    expect(reviewedChanges({ type: "commit", sha: "4e1a9c2b7d0f", title: "Write rows" }, "")).toEqual({
      type: "commit",
      sha: "4e1a9c2b7d0f",
    });
    expect(reviewedChanges({ type: "custom", instructions: "look at the dates" }, "current changes")).toBeNull();
  });

  it("reads the changes it looked at from the agent's words after a resume", () => {
    expect(reviewedChanges(null, "current changes")).toEqual({ type: "uncommitted" });
    expect(reviewedChanges(null, "uncommitted changes")).toEqual({ type: "uncommitted" });
    expect(reviewedChanges(null, "Working tree changes")).toEqual({ type: "uncommitted" });
    expect(reviewedChanges(null, "changes against 'release/2.4'")).toEqual({ type: "base", branch: "release/2.4" });
    expect(reviewedChanges(null, "changes against main")).toEqual({ type: "base", branch: "main" });
    expect(reviewedChanges(null, "commit 4e1a9c2: Write filtered invoice rows as CSV")).toEqual({
      type: "commit",
      sha: "4e1a9c2",
    });
    expect(reviewedChanges(null, "commit 4e1a9c2")).toEqual({ type: "commit", sha: "4e1a9c2" });
    expect(reviewedChanges(null, "Check that the CSV escapes commas")).toBeNull();
    expect(reviewedChanges(null, "commit messages for typos")).toBeNull();
    expect(reviewedChanges(null, "")).toBeNull();
  });

  it("cuts its text at the priority marks", () => {
    expect(priorityMarks("- [P1] Names break [P2]x")).toEqual([
      { text: "- " },
      { priority: 1 },
      { text: " Names break " },
      { priority: 2 },
      { text: "x" },
    ]);
    expect(priorityMarks("No marks, [P] or [PX] or [p1]")).toEqual([{ text: "No marks, [P] or [PX] or [p1]" }]);
  });

  it("draws each priority mark as a tag, leaving code, links and markup in the text as text", () => {
    const root = document.createElement("div");
    root.innerHTML =
      '<div data-testid="markdown"><ul><li>[P1] Names <b>break</b> [P3]</li></ul>' +
      "<p><code>[P2]</code> <a href='#'>[P2]</a> [P2] &lt;img src=x onerror=alert(1)&gt;</p></div>";
    tagPriorities(root);
    const tags = [...root.querySelectorAll(".priority")];
    expect(tags.map((tag) => [tag.className, tag.textContent])).toEqual([
      ["priority p1", "P1"],
      ["priority p3", "P3"],
      ["priority p2", "P2"],
    ]);
    expect(root.querySelector("li")?.textContent).toBe("P1 Names break P3");
    expect(root.querySelector("code")?.textContent).toBe("[P2]");
    expect(root.querySelector("a")?.textContent).toBe("[P2]");
    expect(root.querySelector("img")).toBeNull();
    // Drawn once: a second pass finds nothing more.
    tagPriorities(root);
    expect(root.querySelectorAll(".priority")).toHaveLength(3);
  });
});

describe("a conversation's review", () => {
  function conversation() {
    let now = 1_000;
    const said = new Conversation(() => now);
    const apply = (body: IntegratedEventBody) => said.apply(body as Parameters<Conversation["apply"]>[0]);
    const end = (outcome: "done" | "interrupted" | "failed", error: string | null = null) =>
      apply({
        type: "turnEnded",
        outcome,
        error,
        totalCostUsd: null,
        durationMs: 10,
        usage: null,
      } as IntegratedEventBody);
    return { said, apply, end, tick: (ms = 1000) => (now += ms) };
  }

  it("stands above its turn's run while it runs, then holds the review", () => {
    const { said, apply, end, tick } = conversation();
    said.reviewAsked({ type: "uncommittedChanges" });
    apply({ type: "turnStarted", messages: [] });
    apply({ type: "reviewStarted", target: "uncommitted changes" });
    expect(said.entries.map((entry) => entry.kind)).toEqual(["review", "agent"]);
    expect(said.reviewing).toBe("uncommitted changes");
    expect(nowDoing(said, [])).toBe("Reviewing");
    const started = said.entries[0];
    expect(started.kind === "review" && [started.asked, started.review]).toEqual([{ type: "uncommittedChanges" }, null]);

    tick();
    apply({ type: "reviewed", review: "- [P1] Names with commas break the row" });
    end("done");
    expect(said.reviewing).toBeNull();
    const done = said.entries[0];
    expect(done.kind === "review" && done.review).toBe("- [P1] Names with commas break the row");
    expect(done.kind === "review" && done.reviewedAt).toBe(2_000);
    expect(lastWords(said.entries)).toBe(REVIEW_DONE);
  });

  it("holds no review when the user stopped it", () => {
    const { said, apply, end } = conversation();
    apply({ type: "turnStarted", messages: [] });
    apply({ type: "reviewStarted", target: "changes against 'main'" });
    end("interrupted");
    const started = said.entries[0];
    expect(started.kind === "review" && [started.asked, started.review]).toEqual([null, null]);
    expect(said.turns[started.kind === "review" ? started.turn : -1]?.outcome).toBe("interrupted");
    expect(lastWords(said.entries)).toBeNull();
  });

  it("is drawn from a review heard with no start, as history may hold one", () => {
    const { said, apply, end } = conversation();
    apply({ type: "turnStarted", messages: [] });
    apply({ type: "reviewed", review: "No issues found." });
    end("done");
    const review = said.entries.find((entry) => entry.kind === "review");
    expect(review?.kind === "review" && [review.target, review.review]).toEqual(["", "No issues found."]);
  });
});
