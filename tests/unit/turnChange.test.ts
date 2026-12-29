import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Part, ToolCall } from "$lib/conversation.svelte";
import type { DiffLine, IntegratedFileChange } from "$lib/core";
import { contentBefore, editLines, editsOf, holds, turnChange } from "$lib/turnChange";

const git = {
  content: [] as string[],
  commits: [] as { sha: string; subject: string; time: number }[],
  diffs: {} as Record<string, DiffLine[]>,
  asked: [] as string[],
};

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    gitContent: async () => ({ lines: git.content, binary: false, truncated: false }),
    gitReviewTargets: async () => ({ branch: null, defaultBranch: null, branches: [], commits: git.commits }),
    gitRangeDiff: async (_root: string, range: { sha: string }) => {
      git.asked.push(range.sha);
      return { lines: git.diffs[range.sha] ?? [], binary: false, truncated: false };
    },
  }),
}));

function update(path: string, lines: string[], start = 10, truncated = false): IntegratedFileChange {
  const count = (without: string) => lines.filter((line) => !line.startsWith(without)).length;
  return {
    path,
    kind: "update",
    to: null,
    content: null,
    truncated,
    hunks: [{ oldStart: start, oldLines: count("+"), newStart: start, newLines: count("-"), lines }],
  };
}
const create = (path: string, content: string): IntegratedFileChange => ({ path, kind: "create", to: null, content, truncated: false, hunks: [] });
const edit = (changes: IntegratedFileChange[], over: Partial<ToolCall> = {}) =>
  ({ kind: "tool", tool: "edit", error: false, at: 60_000, changes, ...over }) as unknown as Part;
const is = (path: string) => path === "/a";
const line = (kind: DiffLine["kind"], text: string): DiffLine => ({ kind, text, old: null, new: null });
/** Lines enough before what is looked at for it to stand where it is said to. */
const filler = (count: number) => Array.from({ length: count }, (_, n) => `line ${n + 1}`);

beforeEach(() => Object.assign(git, { content: [], commits: [], diffs: {}, asked: [] }));

describe("the edits a turn made to one file", () => {
  it("are every call's that changed it, in order and with their numbers", () => {
    const edits = editsOf(
      [
        edit([update("/a", [" keep", "-old", "+new"]), update("/b", ["+other"])], { at: 7 }),
        edit([update("/a", ["+last"], 30, true)], { at: 9 }),
      ],
      is,
    );
    expect(edits.at).toBe(7);
    expect(editLines(edits.changes).map(({ kind, text, old, new: now }) => [kind, text, old, now])).toEqual([
      ["hunk", expect.any(String), null, null],
      ["ctx", "keep", 10, 10],
      ["del", "old", 11, null],
      ["add", "new", null, 11],
      ["hunk", expect.any(String), null, null],
      ["add", "last", null, 30],
    ]);
  });

  it("are none for a call that failed or a file no call changed", () => {
    expect(editsOf([edit([update("/a", ["+x"])], { error: true })], is).changes).toEqual([]);
    expect(editsOf([edit([update("/b", ["+x"])])], is).changes).toEqual([]);
  });
});

describe("what a file held before the edits", () => {
  const before = (changes: IntegratedFileChange[], content: string[]) => contentBefore(changes, content);

  it("is told while the file holds what they left", () => {
    const change = update("/a", [" keep", "-old", "+new", " end"], 2);
    expect(before([change], ["top", "keep", "new", "end"])).toEqual(["top", "keep", "old", "end"]);
    expect(before([change], ["top", "keep", "old", "end"])).toBeNull();
  });

  it("is not told of a change undone whose lines the file has elsewhere", () => {
    const change = update("/a", ["-  return cached;", "+  return null;"], 80);
    const undone = ["  return null;", ...filler(78), "  return cached;", "}"];
    expect(before([change], undone)).toBeNull();
    const around = update("/a", [" }", "-  return cached;", "+  return null;", " }"], 79);
    expect(before([around], ["}", "  return null;", "}", ...filler(75), "}", "  return cached;", "}"])).toBeNull();
  });

  it("follows a change that lines above it moved, by the lines around it", () => {
    const change = update("/a", [" fn a", "-old", "+new", " fn b"], 2);
    expect(before([change], ["one", "two", "three", "fn a", "new", "fn b"])).toEqual(["one", "two", "three", "fn a", "old", "fn b"]);
    // Alone, or in two places, it may be another's.
    expect(before([update("/a", ["-old", "+new"], 2)], ["one", "two", "new"])).toBeNull();
    expect(before([change], ["one", "two", "fn a", "new", "fn b", "fn a", "new", "fn b"])).toBeNull();
  });

  it("goes by what the turn left where it changed the same lines twice", () => {
    const twice = [update("/a", ["-old", "+first try"], 1), update("/a", ["-first try", "+second try"], 1)];
    expect(before(twice, ["second try", "end"])).toEqual(["old", "end"]);
    expect(before(twice, ["first try", "end"])).toBeNull();
  });

  it("is nothing told of when the turn put back what it changed", () => {
    expect(before([update("/a", ["-old", "+new"], 1), update("/a", ["-new", "+old"], 1)], ["old"])).toBeNull();
  });

  it("is told of lines only taken out, while they are gone", () => {
    const change = update("/a", ["-old"], 1);
    expect(before([change], ["top"])).toEqual(["old", "top"]);
    expect(before([change], ["old"])).toBeNull();
  });

  it("is what follows a file written whole, whatever was done to it first", () => {
    expect(before([update("/a", ["-x", "+y"]), create("/a", "one\ntwo\n")], ["one", "two"])).toEqual([]);
    expect(before([create("/a", "one\ntwo\n")], ["one"])).toBeNull();
  });

  it("does not trip on line ends", () => {
    expect(before([update("/a", ["-old", "+new\r", "\\ No newline at end of file"], 1)], ["new"])).toEqual(["old"]);
  });
});

describe("a change held by commits", () => {
  it("has each of its lines in them, as many times", () => {
    expect(holds([line("add", "new"), line("del", "old")], ["old"], ["new"])).toBe(true);
    expect(holds([line("add", "new")], ["old"], ["new"])).toBe(false);
    expect(holds([line("add", "new")], [], ["new", "new"])).toBe(false);
    expect(holds([line("add", "new")], ["same"], ["same"])).toBe(false);
  });
});

describe("what a turn did to a file without uncommitted changes", () => {
  const change = update("/a", ["-old", "+new"], 1);
  const asked = (renamed = false) => turnChange("/repo", "a", [edit([change])], is, renamed);
  beforeEach(() => {
    git.content = ["new"];
    git.commits = [{ sha: "c2", subject: "", time: 90 }, { sha: "c1", subject: "", time: 50 }];
    git.diffs = { c2: [line("del", "old"), line("add", "new")] };
  });

  it("is said to be committed when a commit since holds it", async () => {
    expect(await (await asked())?.committed).toBe(true);
    expect(git.asked).toEqual(["c2"]);
  });

  it("is shown without that when no commit since does, or it was before the edit", async () => {
    git.diffs = { c1: git.diffs.c2 };
    const change = await asked();
    expect(change?.lines).toHaveLength(3);
    expect(await change?.committed).toBe(false);
  });

  it("is never said to be committed while a rename is not", async () => {
    expect(await (await asked(true))?.committed).toBe(false);
  });

  it("is nothing once the file no longer holds it", async () => {
    git.content = ["old"];
    expect(await asked()).toBeNull();
  });
});
