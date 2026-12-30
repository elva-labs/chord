import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Part, ToolCall } from "$lib/conversation.svelte";
import type { IntegratedFileChange } from "$lib/core";
import { contentBefore, editLines, editsOf, turnChange } from "$lib/turnChange";

const git = { content: [] as string[], truncated: false };

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    gitContent: async () => ({ lines: git.content, binary: false, truncated: git.truncated }),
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
/** Lines enough before what is looked at for it to stand where it is said to. */
const filler = (count: number) => Array.from({ length: count }, (_, n) => `line ${n + 1}`);

beforeEach(() => Object.assign(git, { content: [], truncated: false }));

describe("the edits a turn made to one file", () => {
  it("are every call's that changed it, in order and with their numbers", () => {
    const edits = editsOf(
      [
        edit([update("/a", [" keep", "-old", "+new"]), update("/b", ["+other"])]),
        edit([update("/a", ["+last"], 30, true)]),
      ],
      is,
    );
    expect(editLines(edits).map(({ kind, text, old, new: now }) => [kind, text, old, now])).toEqual([
      ["hunk", expect.any(String), null, null],
      ["ctx", "keep", 10, 10],
      ["del", "old", 11, null],
      ["add", "new", null, 11],
      ["hunk", expect.any(String), null, null],
      ["add", "last", null, 30],
    ]);
  });

  it("are none for a call that failed or a file no call changed", () => {
    expect(editsOf([edit([update("/a", ["+x"])], { error: true })], is)).toEqual([]);
    expect(editsOf([edit([update("/b", ["+x"])])], is)).toEqual([]);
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

  it("is told when a later edit changed a line close by", () => {
    const change = update("/a", [" a", " b", " c", "-old", "+new", " d", " e", " f"], 1);
    expect(before([change], ["a", "b", "c", "new", "d", "later", "f"])).toEqual(["a", "b", "c", "old", "d", "later", "f"]);
    // Moved as well, beside a line the file has once.
    expect(before([change], ["top", "a", "b", "c", "new", "d", "later", "f"])).not.toBeNull();
    // The nearest line itself is another's now.
    expect(before([change], ["a", "b", "c", "new", "later", "e", "f"])).toBeNull();
  });

  it("takes each run of changed lines in a hunk with its own nearest lines", () => {
    const change = update("/a", [" a", "-old", "+new", "+more", " b", " c", " d", "-gone", " e"], 1);
    expect(before([change], ["a", "new", "more", "b", "later", "d", "e"])).toEqual(["a", "old", "b", "later", "d", "gone", "e"]);
    // One of them undone, the turn's change is not what the file holds.
    expect(before([change], ["a", "old", "b", "later", "d", "e"])).toBeNull();
  });

  it("does not take another's lines for its own by the nearest lines", () => {
    const change = update("/a", [" fn a", " {", "-  return x", "+  return null", " }", " end a"], 1);
    const other = ["fn b", "{", "  return null", "}", "end b"];
    // Undone, with the same lines written elsewhere.
    expect(before([change], ["fn a", "{", "  return x", "}", "end a", ...other])).toBeNull();
    // Written over since, with the same lines elsewhere.
    expect(before([change], ["fn a", "{", "  return y", "}", "end a", ...other])).toBeNull();
    // At its own line, but in two places.
    expect(before([change], ["fn z", "{", "  return null", "}", "end z", ...other])).toBeNull();
  });

  it("does not take a repeated line undone for one still there", () => {
    const change = update("/a", ["  0", "  0", "  0", "+ 0", "  0", "  0", "  0"], 1);
    expect(before([change], [" 0", " 0", " 0", " 0", " 0", " 0"])).toBeNull();
  });

  it("is not told of a place past where the content is cut", () => {
    const gone = update("/a", ["-old"], 5);
    expect(contentBefore([gone], ["one", "two"], true)).toBeNull();
    expect(contentBefore([gone], ["one", "two"])).not.toBeNull();
    expect(contentBefore([update("/a", ["-old"], 1)], ["one", "two"], true)).not.toBeNull();
    // The same lines before the cut are another's.
    const past = update("/a", [" keep", "-old", "+new", " end"], 9);
    expect(contentBefore([past], ["keep", "new", "end"], true)).toBeNull();
  });
});

describe("what a turn did to a file without uncommitted changes", () => {
  const asked = (change = update("/a", ["-old", "+new"], 1)) => turnChange("/repo", "a", [edit([change])], is);

  it("is its edits, while the file holds them", async () => {
    git.content = ["new"];
    expect((await asked())?.lines).toHaveLength(3);
    git.content = ["old"];
    expect(await asked()).toBeNull();
  });

  it("is nothing when the place is past what was read of the file", async () => {
    git.content = ["one"];
    git.truncated = true;
    expect(await asked(update("/a", ["-old"], 9))).toBeNull();
  });
});
