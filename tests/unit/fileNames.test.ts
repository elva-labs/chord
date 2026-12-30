import { withLoginCore } from "../fakeLogins";
import { workspace, reset as resetWorkspace } from "$lib/workspace.svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { cameAndWent, fileNamed, namesRead, paneReads, readNames, resetNames } from "$lib/fileNames.svelte";
import { clear, files, refresh, setScope } from "$lib/files.svelte";

const ROOT = "/repo";

const git = {
  files: [] as string[],
  fail: false,
  status: [] as { path: string; status: string; add: number; del: number; binary: boolean }[],
  wait: null as Promise<void> | null,
};

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    async gitFiles() {
      const listed = git.files;
      const wait = git.wait;
      git.wait = null;
      await wait;
      if (git.fail) throw new Error("gone");
      return listed;
    },
    gitStatus: async () => git.status,
  }),
}));

const named = (text: string, cwd = ROOT) => fileNamed(text, ROOT, cwd)?.path ?? null;

beforeEach(async () => {
  clear();
  files.readFrom = null;
  resetNames();
  git.fail = false;
  git.status = [];
  git.wait = null;
  git.files = ["README.md", "Makefile", "docs/README.md", "src/lib.rs", "src/cache/mod.rs", "src/auth/mod.rs", "bin/run"];
  await readNames(ROOT);
});

describe("the file an answer names", () => {
  it("is found by its path, its whole path or the end of it", () => {
    expect(named("src/lib.rs")).toBe("src/lib.rs");
    expect(named("./src/lib.rs")).toBe("src/lib.rs");
    expect(named("/repo/src/lib.rs")).toBe("src/lib.rs");
    expect(named("lib.rs")).toBe("src/lib.rs");
    expect(named("cache/mod.rs")).toBe("src/cache/mod.rs");
  });

  it("is none when two files end in the name, but an exact path is that file", () => {
    expect(named("mod.rs")).toBeNull();
    expect(named("README.md")).toBe("README.md");
  });

  it("is none for a command, a missing file, another folder or a bare word deeper in", () => {
    for (const text of ["cat src/lib.rs", "src/gone.rs", "/repository/src/lib.rs", "/repo/src/gone.rs", "/else/src/lib.rs", "run", ""])
      expect(named(text), text).toBeNull();
    expect(named("Makefile")).toBe("Makefile");
  });

  it("is taken from where the agent runs first", () => {
    expect(named("README.md", "/repo/docs")).toBe("docs/README.md");
    expect(named("mod.rs", "/repo/src/cache")).toBe("src/cache/mod.rs");
  });

  it("carries the lines named with it", () => {
    const lines = (text: string) => fileNamed(text, ROOT, ROOT)?.lines;
    expect(lines("src/lib.rs")).toBeNull();
    expect(lines("src/lib.rs:42")).toEqual({ from: 42, to: 42 });
    expect(lines("src/lib.rs:42:7")).toEqual({ from: 42, to: 42 });
    expect(lines("src/lib.rs:42-50")).toEqual({ from: 42, to: 50 });
    expect(lines("src/lib.rs:50-42")).toEqual({ from: 50, to: 50 });
  });

  it("may be one that changed since the folder was read", () => {
    files.changed = [{ path: "src/new.rs", status: "A", add: 1, del: 0, binary: false }];
    expect(named("new.rs")).toBeNull();
    files.readFrom = ROOT;
    expect(named("new.rs")).toBe("src/new.rs");
  });

  it("goes by the newest read, whichever answers first", async () => {
    let answer = () => {};
    git.wait = new Promise((resolve) => (answer = resolve));
    git.files = ["old.rs"];
    const slow = readNames(ROOT);
    git.files = ["new.rs"];
    await readNames(ROOT);
    answer();
    await slow;
    expect(named("new.rs")).toBe("new.rs");
    expect(named("old.rs")).toBeNull();
  });

  it("is looked up in the pane's own listing while it has one", async () => {
    resetWorkspace();
    workspace.open.push({ path: ROOT, name: "repo", repository: ROOT, isGit: true });
    workspace.active = ROOT;
    git.status = [{ path: "src/lib.rs", status: "M", add: 1, del: 0, binary: false }];
    await refresh();
    expect(paneReads(ROOT)).toBe(false);
    expect(cameAndWent(ROOT)).toBe("");
    git.status = [...git.status, { path: "src/made.rs", status: "A", add: 1, del: 0, binary: false }];
    await refresh();
    expect(cameAndWent(ROOT)).toBe("Asrc/made.rs");
    git.files = [...git.files, "src/later.rs"];
    await setScope("all");
    expect(paneReads(ROOT)).toBe(true);
    expect(named("later.rs")).toBe("src/later.rs");
    resetWorkspace();
  });

  it("keeps the names it had when the folder cannot be read", async () => {
    git.fail = true;
    await readNames(ROOT);
    expect(named("lib.rs")).toBe("src/lib.rs");
    await readNames("/other");
    expect(namesRead("/other")).toBe(false);
  });
});
