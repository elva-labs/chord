import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fileNamed, namesRead, readNames, resetNames } from "$lib/fileNames.svelte";
import { clear, files } from "$lib/files.svelte";

const ROOT = "/repo";

const git = { files: [] as string[], fail: false };

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    async gitFiles() {
      if (git.fail) throw new Error("gone");
      return git.files;
    },
  }),
}));

const named = (text: string, cwd = ROOT) => fileNamed(text, ROOT, cwd)?.path ?? null;

beforeEach(async () => {
  clear();
  files.readFrom = null;
  resetNames();
  git.fail = false;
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
    for (const text of ["cat src/lib.rs", "src/gone.rs", "/repository/src/lib.rs", "/else/src/lib.rs", "run", ""])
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

  it("keeps the names it had when the folder cannot be read", async () => {
    git.fail = true;
    await readNames(ROOT);
    expect(named("lib.rs")).toBe("src/lib.rs");
    await readNames("/other");
    expect(namesRead("/other")).toBe(false);
  });
});
