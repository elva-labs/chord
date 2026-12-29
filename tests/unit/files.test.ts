import { withLoginCore } from "../fakeLogins";
import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  absolute,
  basename,
  canDiff,
  canRender,
  changedCount,
  clear,
  closeViewer,
  comeBackTo,
  chosenView,
  deselect,
  effectiveView,
  filtering,
  isPicture,
  knownClean,
  openAt,
  leaveRange,
  pickFile,
  rangeOfRev,
  rangeSaid,
  showDiff,
  showNamed,
  showRange,
  showRangeChanges,
  requestField,
  search,
  searchingLines,
  setMode,
  setQuery,
  SEARCH_DELAY,
  SUPERSEDED,
  visible,
  files,
  isOpen,
  listed,
  newBrowserTab,
  openBrowser,
  refresh,
  reveal,
  select,
  selectedEntry,
  setScope,
  setView,
  showBrowser,
  showMedia,
  shownChanged,
  showPluginView,
  toggleDir,
  toggleScope,
  toggleView,
  turnOf,
  views,
} from "$lib/files.svelte";
import { buildTree } from "$lib/tree";
import { workspace, reset as resetWorkspace } from "$lib/workspace.svelte";
import { browser, resetBrowser } from "$lib/browser.svelte";
import { enterReview, layout } from "$lib/layout.svelte";

const ROOT = "/repo";

/** What the core would report. Reassigned per test to stand in for git. */
import type { BrowserOwner, ChangedFile, TreePart, TreeRead } from "$lib/core";

const HERE: BrowserOwner = { kind: "project", path: ROOT };

const fake = {
  status: [] as {
    path: string;
    status: string;
    add: number;
    del: number;
    binary: boolean;
  }[],
  fileList: [] as string[],
  diff: {
    lines: [{ kind: "hunk", text: "@@ -1 +1 @@", old: null, new: null }],
    binary: false,
    truncated: false,
  },
  content: { lines: ["one", "two"], binary: false, truncated: false },
  statusCalls: 0,
  hits: [] as { path: string; line: number; text: string }[],
  grepCalls: [] as { query: string; scope: string }[],
  grepFail: null as string | null,
  grepTruncated: false,
  diffCalls: 0,
  inRange: [] as { path: string; status: string; add: number; del: number; binary: boolean }[],
  rangeCalls: [] as { method: string; range: unknown; file?: string }[],
  rangeFail: null as string | null,
  fail: null as string | null,
  browserOpenCalls: [] as { url: string | null; owner: unknown }[],
  /** The core's tree read, when the test stands one in. */
  tree: undefined as
    | ((
        root: string,
        statusSince: number | null,
        filesSince: number | null,
        all: boolean,
      ) => Promise<TreeRead>)
    | undefined,
};

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    get gitTree() {
      return fake.tree;
    },
    async gitStatus() {
      fake.statusCalls += 1;
      if (fake.fail !== null) throw new Error(fake.fail);
      return fake.status;
    },
    async gitFiles() {
      return fake.fileList;
    },
    async gitGrep(_root: string, query: string, scope: string) {
      fake.grepCalls.push({ query, scope });
      if (fake.grepFail !== null) throw new Error(fake.grepFail);
      return { hits: fake.hits, truncated: fake.grepTruncated };
    },
    async gitDiff() {
      fake.diffCalls += 1;
      return fake.diff;
    },
    async gitRangeStatus(_root: string, range: unknown) {
      fake.rangeCalls.push({ method: "status", range });
      if (fake.rangeFail !== null) throw new Error(fake.rangeFail);
      return fake.inRange;
    },
    async gitRangeDiff(_root: string, range: unknown, file: string) {
      fake.rangeCalls.push({ method: "diff", range, file });
      return { lines: [{ kind: "add", text: `+ ${file}`, old: null, new: 1 }], binary: false, truncated: false };
    },
    async gitContent() {
      return fake.content;
    },
    async gitWatch() {},
    async onGitChanged() {
      return () => {};
    },
    async setWindowTitle() {},
    async projectInfo(path: string) {
      return { path, name: path, repository: path, isGit: true };
    },
    async browserFocus() {
      return { tabs: browser.tabs, owner: browser.owner, active: browser.active };
    },
    async browserOpen(url: string | null, owner: BrowserOwner) {
      fake.browserOpenCalls.push({ url, owner });
      const id = fake.browserOpenCalls.length;
      const tab = {
        id,
        url: url ?? "about:blank",
        title: "",
        home: url,
        opener: { kind: "user" as const },
        owner,
        front: true,
        loading: false,
        canGoBack: false,
        canGoForward: false,
        error: null,
      };
      return { tabs: [tab], owner, active: id };
    },
  }),
}));

const hit = (path: string, line: number, text: string) => ({
  path,
  line,
  text,
});

const changed = (path: string, status = "M", add = 2, del = 1) => ({
  path,
  status,
  add,
  del,
  binary: false,
});

beforeEach(() => {
  fake.tree = undefined;
  localStorage.clear();
  clear();
  files.view = "diff";
  resetWorkspace();
  resetBrowser();
  workspace.open.push({
    path: ROOT,
    name: "repo",
    repository: ROOT,
    isGit: true,
  });
  workspace.active = ROOT;

  fake.status = [
    changed("src/cache/mod.rs"),
    changed("src/lib.rs"),
    changed("gone.rs", "D", 0, 41),
  ];
  fake.fileList = [
    "Cargo.toml",
    "src/cache/mod.rs",
    "src/lib.rs",
    "src/main.rs",
  ];
  fake.statusCalls = 0;
  fake.diffCalls = 0;
  fake.inRange = [changed("src/export/csv.ts", "M", 42, 3), changed("src/export/download.ts", "A", 18, 0)];
  fake.rangeCalls = [];
  fake.rangeFail = null;
  fake.fail = null;
  fake.hits = [];
  fake.grepCalls = [];
  fake.grepFail = null;
  fake.grepTruncated = false;
  fake.browserOpenCalls = [];
});

describe("refresh", () => {
  const change = (path: string, add = 1): ChangedFile => ({
    path,
    status: "A",
    add,
    del: 0,
    binary: false,
  });
  const part = <T>(version: number, over: Partial<TreePart<T>> = {}): TreePart<T> => ({
    version,
    full: null,
    added: [],
    removed: [],
    ...over,
  });

  it("asks for what changed since the versions it holds, and a tree that did not move changes nothing", async () => {
    const asked: [number | null, number | null, boolean][] = [];
    const answers: TreeRead[] = [
      {
        status: part(1, { full: [change("shots/a.png"), change("shots/b.png")] }),
        files: part(2, { full: ["README.md", "shots/a.png", "shots/b.png"] }),
      },
      { status: part(1), files: part(2) },
    ];
    fake.tree = async (_root, statusSince, filesSince, all) => {
      asked.push([statusSince, filesSince, all]);
      return answers.shift()!;
    };
    await setScope("all");
    const everything = files.everything;
    const changed = files.changed;
    expect(everything.map((file) => file.path)).toEqual(["README.md", "shots/a.png", "shots/b.png"]);

    await refresh();
    expect(asked).toEqual([
      [null, null, true],
      [1, 2, true],
    ]);
    // Nothing was put in place, so nothing that draws the list runs again.
    expect(files.everything).toBe(everything);
    expect(files.changed).toBe(changed);
  });

  it("puts what changed in place of what the window held", async () => {
    const answers: TreeRead[] = [
      {
        status: part(1, { full: [change("shots/a.png"), change("shots/b.png")] }),
        files: part(2, { full: ["README.md", "shots/a.png", "shots/b.png"] }),
      },
      {
        status: part(3, { added: [change("shots/a.png", 7), change("shots/c.png")], removed: ["shots/b.png"] }),
        files: part(4, { added: ["shots/c.png"], removed: ["shots/b.png"] }),
      },
    ];
    fake.tree = async () => answers.shift()!;
    await setScope("all");
    await refresh();
    expect(files.changed.map((file) => [file.path, file.add])).toEqual([
      ["shots/a.png", 7],
      ["shots/c.png", 1],
    ]);
    expect(files.everything.map((file) => [file.path, file.status])).toEqual([
      ["README.md", null],
      ["shots/a.png", "A"],
      ["shots/c.png", "A"],
    ]);
  });

  it("asks once more when a read from elsewhere stopped its own", async () => {
    let asked = 0;
    fake.tree = async () => {
      asked += 1;
      if (asked === 1) throw new Error(SUPERSEDED);
      return { status: part(1, { full: [change("a.txt")] }), files: null };
    };
    await refresh();
    expect(asked).toBe(2);
    expect(files.changed.map((file) => file.path)).toEqual(["a.txt"]);
    expect(files.error).toBeNull();
  });

  it("drops a read stopped twice, without an error", async () => {
    fake.tree = async () => {
      throw new Error(SUPERSEDED);
    };
    await refresh();
    expect(files.error).toBeNull();
  });

  // The window knows the core's error by its words.
  it("knows the core's words for a read a newer one stopped", () => {
    const git = readFileSync(`${process.cwd()}/src-tauri/crates/core/src/git.rs`, "utf8");
    expect(git).toContain(`pub const SUPERSEDED: &str = "${SUPERSEDED}";`);
  });

  it("reads the changed files from the core", async () => {
    await refresh();
    expect(changedCount()).toBe(3);
    expect(listed().map((f) => f.path)).toContain("src/lib.rs");
  });

  it("reports an error rather than showing a stale tree", async () => {
    await refresh();
    fake.fail = "not a git repository";
    await refresh();

    expect(files.error).toContain("not a git repository");
    expect(listed()).toHaveLength(0);
  });

  it("shows nothing when no project is open", async () => {
    resetWorkspace();
    await refresh();
    expect(listed()).toHaveLength(0);
    expect(fake.statusCalls).toBe(0);
  });

  // The watcher says the tree moved; the pane asks again.
  it("re-reads on every call, because the core keeps no state", async () => {
    await refresh();
    await refresh();
    expect(fake.statusCalls).toBe(2);
  });

  it("re-reads the open file's diff, which the agent may have changed", async () => {
    await refresh();
    await select("src/lib.rs");
    const before = fake.diffCalls;

    await refresh();
    expect(fake.diffCalls).toBeGreaterThan(before);
  });

  // A file shown from outside the tree changed: what shows it reads it
  // again, without the tree being asked for.
  it("counts a change to a shown file apart from the tree moving", async () => {
    await refresh();
    const reads = files.treeReads;
    const calls = fake.statusCalls;
    shownChanged();
    expect(files.shownReads).toBe(1);
    expect(files.treeReads).toBe(reads);
    expect(fake.statusCalls).toBe(calls);
  });
});

describe("scope", () => {
  it("lists only changed files by default", async () => {
    await refresh();
    expect(listed()).toHaveLength(3);
    expect(listed().every((f) => f.status !== null)).toBe(true);
  });

  it("adds unchanged files in the all-files scope", async () => {
    await refresh();
    await setScope("all");

    const paths = listed().map((f) => f.path);
    expect(paths).toContain("Cargo.toml");
    expect(paths).toContain("src/main.rs");
    expect(listed().some((f) => f.status === null)).toBe(true);
  });

  it("keeps status and counts on files that appear in both", async () => {
    await refresh();
    await setScope("all");

    const entry = listed().find((f) => f.path === "src/lib.rs")!;
    expect(entry.status).toBe("M");
    expect(entry.add).toBe(2);
  });

  // A deleted file is in status but no longer in the listing.
  it("still shows a deleted file in the all-files scope", async () => {
    await refresh();
    await setScope("all");
    expect(listed().map((f) => f.path)).toContain("gone.rs");
  });

  it("only asks for the full listing when it is needed", async () => {
    await refresh();
    expect(files.everythingLoaded).toBe(false);
    await setScope("all");
    expect(files.everythingLoaded).toBe(true);
  });

  it("toggles between the two", async () => {
    await refresh();
    await toggleScope();
    expect(files.scope).toBe("all");
    await toggleScope();
    expect(files.scope).toBe("changed");
  });

  it("drops a selection that narrowing the scope removes", async () => {
    await refresh();
    await setScope("all");
    await select("Cargo.toml");
    await setScope("changed");

    expect(files.selected).toBeNull();
    expect(files.diff).toBeNull();
  });

  it("keeps a selection that survives the narrowing", async () => {
    await refresh();
    await setScope("all");
    await select("src/lib.rs");
    await setScope("changed");
    expect(files.selected).toBe("src/lib.rs");
  });
});

describe("the search field", () => {
  it("narrows the tree to paths holding every word, in any order", async () => {
    await refresh();
    setQuery("cache mod");
    expect(filtering()).toBe(true);
    expect(visible().map((f) => f.path)).toEqual(["src/cache/mod.rs"]);
    setQuery("LIB");
    expect(visible().map((f) => f.path)).toEqual(["src/lib.rs"]);
    setQuery("");
    expect(filtering()).toBe(false);
    expect(visible()).toHaveLength(3);
  });

  it("holds every folder open while narrowing", async () => {
    await refresh();
    toggleDir({ path: "src", hasChange: true });
    expect(isOpen({ path: "src", hasChange: true })).toBe(false);
    setQuery("lib");
    expect(isOpen({ path: "src", hasChange: true })).toBe(true);
  });

  it("searches inside files in lines mode, after a pause, in the scope", async () => {
    vi.useFakeTimers();
    try {
      await refresh();
      fake.hits = [hit("src/lib.rs", 3, "fn main() {")];
      setMode("lines");
      setQuery("main");
      expect(fake.grepCalls).toEqual([]);
      await vi.advanceTimersByTimeAsync(SEARCH_DELAY + 10);
      expect(fake.grepCalls).toEqual([{ query: "main", scope: "changed" }]);
      expect(files.hits).toEqual(fake.hits);
      expect(searchingLines()).toBe(true);

      // Typing on restarts the pause: one search for the whole word.
      setQuery("mai");
      setQuery("main(");
      await vi.advanceTimersByTimeAsync(SEARCH_DELAY + 10);
      expect(fake.grepCalls).toHaveLength(2);
      expect(fake.grepCalls[1].query).toBe("main(");
    } finally {
      vi.useRealTimers();
    }
  });

  it("searches at once on request, and says when the list was cut", async () => {
    await refresh();
    fake.hits = [hit("a.rs", 1, "x")];
    fake.grepTruncated = true;
    setMode("lines");
    files.query = "x";
    await search();
    expect(files.hits).toHaveLength(1);
    expect(files.hitsTruncated).toBe(true);
    expect(files.searching).toBe(false);
  });

  it("reports a search that failed, and keeps the tree", async () => {
    await refresh();
    fake.grepFail = "git grep exploded";
    setMode("lines");
    files.query = "x";
    await search();
    expect(files.error).toContain("exploded");
    expect(files.hits).toEqual([]);
  });

  it("drops the hits on the way back to files mode", async () => {
    await refresh();
    fake.hits = [hit("a.rs", 1, "x")];
    setMode("lines");
    files.query = "x";
    await search();
    setMode("files");
    expect(files.hits).toEqual([]);
    expect(searchingLines()).toBe(false);
  });

  it("opens a file at a line as the whole file, marked there", async () => {
    await refresh();
    await openAt("src/lib.rs", 7);
    expect(files.selected).toBe("src/lib.rs");
    expect(effectiveView()).toBe("content");
    expect(files.target).toEqual({ path: "src/lib.rs", line: 7, view: "content" });
    // The mark and the view are that place's; another file has neither.
    await select("src/cache/mod.rs");
    expect(files.target).toBeNull();
    expect(effectiveView()).toBe("diff");
  });

  // What the agent asked to show: a range with a note, the file open in the
  // viewer even when git has not changed it, which takes the whole tree.
  it("shows a range with a note, widening the scope to a file git left alone", async () => {
    await refresh();
    expect(files.scope).toBe("changed");
    await showRange("src/main.rs", 3, 5, "The entry point.");
    expect(files.scope).toBe("all");
    expect(files.selected).toBe("src/main.rs");
    expect(effectiveView()).toBe("content");
    expect(files.target).toEqual({
      path: "src/main.rs",
      line: 3,
      to: 5,
      note: "The entry point.",
      view: "content",
    });
    expect(layout.mode).toBe("reviewing");

    // A changed file needs no widening.
    clear();
    await refresh();
    await showRange("src/lib.rs", 2, 1, null);
    expect(files.scope).toBe("changed");
    expect(files.target).toEqual({
      path: "src/lib.rs",
      line: 2,
      to: 2,
      note: null,
      view: "content",
    });
  });

  // The diff tool on a file the listing lacks, such as one in another
  // checkout taken relative to this one: the viewer says why it shows
  // nothing rather than standing empty.
  it("says plainly when the file the agent named is not in the tree", async () => {
    await refresh();
    await showDiff(".claude/worktrees/fix/src/a.rs", "The fix.");
    expect(layout.mode).toBe("reviewing");
    expect(files.selected).toBeNull();
    expect(files.unshown).toEqual({
      path: ".claude/worktrees/fix/src/a.rs",
      why: "Git doesn't list this file in repo, so it can't be shown here.",
    });
    // Choosing a file puts the explanation away.
    await select("src/lib.rs");
    expect(files.unshown).toBeNull();
  });

  // A file made after the tree was last read is looked for in a fresh read.
  it("finds a file made since the tree was read", async () => {
    await refresh();
    await setScope("all");
    fake.fileList = [...fake.fileList, "src/new.rs"];
    await showDiff("src/new.rs", null);
    expect(files.selected).toBe("src/new.rs");
    expect(files.unshown).toBeNull();
    expect(files.target).toMatchObject({ path: "src/new.rs", diff: true });
  });

  // A committed file has no uncommitted diff: it opens as it is, marked as
  // asked for as a diff so the viewer says so.
  it("opens an unchanged file as it is when its diff is asked for", async () => {
    await refresh();
    await showDiff("src/main.rs", "The entry point.");
    expect(files.selected).toBe("src/main.rs");
    expect(effectiveView()).toBe("content");
    expect(fake.diffCalls).toBe(0);
    expect(files.target).toEqual({
      path: "src/main.rs",
      line: 0,
      note: "The entry point.",
      diff: true,
      rev: null,
      view: "diff",
    });
  });

  // The view picked holds from file to file while the viewer is open. One
  // asked for with a place is that place's alone.
  it("goes back to the view picked after a place asked for in another", async () => {
    await refresh();
    await showRange("src/lib.rs", 1, 1, null);
    expect(chosenView()).toBe("content");
    await select("src/cache/mod.rs");
    expect(chosenView()).toBe("diff");
    setView("content");
    await select("src/lib.rs");
    expect(chosenView()).toBe("content");
    await showDiff("src/lib.rs", null);
    expect(chosenView()).toBe("diff");
    // Picking puts the place's own view away.
    setView("content");
    expect(chosenView()).toBe("content");
  });

  it("opens on the diff again once the viewer has closed", async () => {
    await refresh();
    await select("src/lib.rs");
    setView("content");
    closeViewer();
    await select("src/lib.rs");
    expect(chosenView()).toBe("diff");
  });

  describe("a file an answer names", () => {
    const named = (over: Partial<Parameters<typeof showNamed>[1]> = {}) => ({
      lines: null,
      turn: vi.fn(async () => null),
      wanted: () => true,
      ...over,
    });

    it("opens a changed one on its diff, without asking what the turn did", async () => {
      await refresh();
      const ask = named({ lines: { from: 4, to: 6 } });
      expect(await showNamed("src/lib.rs", ask)).toBe(true);
      expect(files.target).toMatchObject({ path: "src/lib.rs", line: 4, to: 6 });
      expect(effectiveView()).toBe("diff");
      expect(files.scope).toBe("changed");
      expect(ask.turn).not.toHaveBeenCalled();
      expect(layout.mode).toBe("reviewing");
    });

    it("shows what the turn did to one that was committed since", async () => {
      await refresh();
      const lines = [{ kind: "add" as const, text: "one", old: null, new: 1 }];
      await showNamed("src/main.rs", named({ turn: async () => ({ lines, truncated: false, committed: Promise.resolve(true) }) }));
      expect(effectiveView()).toBe("diff");
      await vi.waitFor(() => expect(files.diff?.lines).toEqual(lines));
      expect(fake.diffCalls).toBe(0);
      // Changed again, the file's own changes go before the turn's.
      fake.status = [...fake.status, { path: "src/main.rs", status: "M", add: 1, del: 0, binary: false }];
      await refresh();
      expect(turnOf(selectedEntry())).toBeNull();
      expect(fake.diffCalls).toBe(1);
    });

    it("opens lines named in an unchanged Markdown file in its source, for that place only", async () => {
      fake.fileList = [...fake.fileList, "README.md"];
      await refresh();
      await showNamed("README.md", named({ lines: { from: 2, to: 2 } }));
      expect(effectiveView()).toBe("content");
      await showNamed("README.md", named());
      expect(effectiveView()).toBe("rendered");
      expect(files.view).toBe("diff");
    });

    it("shows a deleted one by its diff, whatever view was picked, and keeps the pick", async () => {
      fake.status = [...fake.status, { path: "src/gone.rs", status: "D", add: 0, del: 4, binary: false }];
      await refresh();
      await select("src/lib.rs");
      setView("content");
      await showNamed("src/gone.rs", named());
      expect(views()).toEqual(["diff"]);
      expect(effectiveView()).toBe("diff");
      toggleView();
      expect(effectiveView()).toBe("diff");
      await showNamed("src/lib.rs", named());
      expect(effectiveView()).toBe("content");
    });

    it("is not said to have no uncommitted changes while a rename is not committed", async () => {
      await refresh();
      expect(knownClean()).toBe(true);
      files.changed = [...files.changed, { path: "src/before.rs", status: "R", add: 0, del: 0, binary: false }];
      expect(knownClean()).toBe(false);
    });

    it("opens one with nothing to compare as it is", async () => {
      await refresh();
      await showNamed("src/main.rs", named());
      expect(files.scope).toBe("all");
      expect(effectiveView()).toBe("content");
    });

    it("shows the later of two asked for close together", async () => {
      await refresh();
      const first = showNamed("src/main.rs", named());
      const second = showNamed("src/lib.rs", named());
      expect(await Promise.all([first, second])).toEqual([false, true]);
      expect(files.selected).toBe("src/lib.rs");
    });

    it("opens nothing once the answer has left the screen", async () => {
      await refresh();
      const ask = named({ wanted: () => false });
      expect(await showNamed("src/lib.rs", ask)).toBe(false);
      expect(files.selected).toBeNull();
    });

    it("leads back to the name on closing, once, and only from the pane", async () => {
      await refresh();
      const back = { hold: vi.fn(() => true), focus: vi.fn() };
      const openIt = async (focus: "changes" | "agent") => {
        await showNamed("src/lib.rs", named());
        comeBackTo(back);
        layout.focus = focus;
      };
      await openIt("agent");
      closeViewer();
      expect(back.focus).not.toHaveBeenCalled();
      await openIt("changes");
      closeViewer();
      expect(back.focus).toHaveBeenCalledOnce();
      await showDiff("src/lib.rs", null);
      layout.focus = "changes";
      closeViewer();
      expect(back.focus).toHaveBeenCalledOnce();
    });

    it("leads back nowhere when the name has left the view", async () => {
      await refresh();
      await showNamed("src/lib.rs", named());
      const focus = vi.fn();
      comeBackTo({ hold: () => false, focus });
      layout.focus = "changes";
      closeViewer();
      expect(focus).not.toHaveBeenCalled();
    });
  });

  // With a commit named, the file's change in it is the diff shown, though
  // git sees no uncommitted change to it.
  it("shows the file's change in the commit the agent named", async () => {
    await refresh();
    const before = fake.diffCalls;
    await showDiff("src/main.rs", null, "dac43e15");
    const commit = { type: "commit", sha: "dac43e15" };
    expect(fake.rangeCalls).toEqual([{ method: "diff", range: commit, file: "src/main.rs" }]);
    expect(fake.diffCalls).toBe(before);
    expect(views()).toContain("diff");
    expect(effectiveView()).toBe("diff");
    expect(files.diff?.lines.map((line) => line.text)).toEqual(["+ src/main.rs"]);
    // Another file is read against the last commit again.
    await select("src/lib.rs");
    expect(fake.rangeCalls).toHaveLength(1);
    expect(fake.diffCalls).toBe(before + 1);
  });

  it("reads a range the agent named between its two ends", async () => {
    await refresh();
    await showDiff("src/main.rs", null, "main..dac43e15");
    expect(fake.rangeCalls).toEqual([
      { method: "diff", range: { type: "between", from: "main", to: "dac43e15" }, file: "src/main.rs" },
    ]);
    expect(rangeOfRev("main..")).toEqual({ type: "between", from: "main", to: "HEAD" });
    expect(rangeOfRev(null)).toBeNull();
  });

  // The user picking the file in the tree wants it as it is now, not the
  // commit's change the agent asked for.
  it("lets the commit go when the user picks the file in the tree", async () => {
    await refresh();
    await showDiff("src/main.rs", null, "dac43e15");
    await pickFile("src/main.rs");
    expect(files.target).toBeNull();
    // Unchanged since the last commit, it has no diff to read.
    expect(fake.rangeCalls).toHaveLength(1);
    expect(files.diff).toBeNull();
    expect(views()).not.toContain("diff");
  });

  it("hands the field to a chord in the mode asked for", () => {
    const before = files.fieldRequests;
    requestField("lines");
    expect(files.mode).toBe("lines");
    expect(files.fieldRequests).toBe(before + 1);
  });

  it("forgets the query with the project", async () => {
    await refresh();
    setQuery("lib");
    setMode("lines");
    clear();
    expect(files.query).toBe("");
    expect(files.mode).toBe("files");
  });
});

describe("letting go", () => {
  it("clears the selection and what was loaded for it", async () => {
    await refresh();
    await select("src/lib.rs");
    deselect();
    expect(files.selected).toBeNull();
    expect(files.diff).toBeNull();
    expect(files.content).toBeNull();
    expect(selectedEntry()).toBeNull();
  });

  // Escape and a click on the empty part of the tree both mean "done with
  // that file": the highlight goes with the viewer.
  it("closes the viewer and lets the file go together", async () => {
    await refresh();
    await select("src/lib.rs");
    layout.width = 1600;
    enterReview();
    expect(layout.mode).toBe("reviewing");
    closeViewer();
    expect(layout.mode).toBe("working");
    expect(files.selected).toBeNull();
  });

  it("is harmless with nothing selected and no viewer open", () => {
    expect(() => closeViewer()).not.toThrow();
    expect(files.selected).toBeNull();
  });
});

/** The browser is a fourth kind the viewer can hold, alongside a file,
    media and a plugin's page: only one is ever showing. */
describe("the browser as a viewer kind", () => {
  const mediaItem = {
    id: "m1",
    owner: "project:/repo",
    project: ROOT,
    files: ["screenshot.png"],
    caption: null,
    at: 0,
  };
  const pluginPage = {
    key: "src/todos",
    source: "src",
    plugin: "todos",
    project: ROOT,
    width: "wide" as const,
    html: "<p>todo</p>",
  };

  it("opens the viewer and puts away a file that was open", async () => {
    await refresh();
    await select("src/lib.rs");
    expect(files.selected).toBe("src/lib.rs");

    showBrowser();

    expect(browser.showing).toBe(true);
    expect(files.selected).toBeNull();
    expect(layout.mode).toBe("reviewing");
  });

  it("selecting a file puts the browser away", async () => {
    await refresh();
    showBrowser();
    expect(browser.showing).toBe(true);

    await select("src/lib.rs");

    expect(browser.showing).toBe(false);
    expect(files.selected).toBe("src/lib.rs");
  });

  it("showing media puts the browser away", () => {
    showBrowser();
    showMedia(mediaItem);
    expect(browser.showing).toBe(false);
    expect(files.media).toEqual(mediaItem);
  });

  it("showing a plugin's page puts the browser away", () => {
    showBrowser();
    showPluginView(pluginPage);
    expect(browser.showing).toBe(false);
    expect(files.pluginView).toEqual(pluginPage);
  });

  it("showing the browser puts away media and a plugin's page", () => {
    showMedia(mediaItem);
    showBrowser();
    expect(files.media).toBeNull();

    showPluginView(pluginPage);
    showBrowser();
    expect(files.pluginView).toBeNull();
  });

  it("closeViewer hides the browser along with leaving review", () => {
    showBrowser();
    closeViewer();
    expect(browser.showing).toBe(false);
    expect(layout.mode).toBe("working");
  });

  it("does nothing to the browser when it was not showing", async () => {
    await refresh();
    await select("src/lib.rs");
    expect(browser.showing).toBe(false);
    deselect();
    expect(browser.showing).toBe(false);
  });
});

describe("newBrowserTab", () => {
  it("opens a tab and shows the browser, whatever is open already", async () => {
    await newBrowserTab();
    await newBrowserTab();

    expect(fake.browserOpenCalls).toEqual([
      { url: null, owner: HERE },
      { url: null, owner: HERE },
    ]);
    expect(browser.showing).toBe(true);
  });
});

/** What the "⋯" menu's Browser item calls to open the viewer on the
    browser. */
describe("openBrowser", () => {
  it("opens a tab first when none is open, then shows the browser", async () => {
    expect(browser.tabs).toEqual([]);

    await openBrowser();

    expect(fake.browserOpenCalls).toEqual([{ url: null, owner: HERE }]);
    expect(browser.tabs.length).toBe(1);
    expect(browser.showing).toBe(true);
  });

  it("shows the browser without opening another tab when one is already open", async () => {
    browser.tabs = [
      {
        id: 1,
        url: "https://example.com/",
        title: "",
        home: "https://example.com/",
        opener: { kind: "user" },
        owner: HERE,
        front: true,
        loading: false,
        canGoBack: false,
        canGoForward: false,
        error: null,
      },
    ];
    browser.owner = HERE;
    browser.active = 1;

    await openBrowser();

    expect(fake.browserOpenCalls).toEqual([]);
    expect(browser.showing).toBe(true);
  });
});

describe("a range of commits", () => {
  const BASE = { type: "base", branch: "main" } as const;
  const COMMIT = { type: "commit", sha: "4e1a9c2b7d0f" } as const;

  it("lists its files in place of the working tree's and opens the first as its diff", async () => {
    await refresh();
    await showRangeChanges(BASE);
    expect(files.range).toEqual(BASE);
    expect(listed().map((file) => file.path)).toEqual(["src/export/csv.ts", "src/export/download.ts"]);
    expect(files.selected).toBe("src/export/csv.ts");
    expect(layout.mode).toBe("reviewing");
    expect(effectiveView()).toBe("diff");
    expect(views()).toEqual(["diff"]);
    expect(files.diff?.lines[0].text).toBe("+ src/export/csv.ts");
    expect(files.content).toBeNull();
    expect(fake.rangeCalls).toEqual([
      { method: "status", range: BASE },
      { method: "diff", range: BASE, file: "src/export/csv.ts" },
    ]);
  });

  it("says what it lists", () => {
    expect(rangeSaid(BASE)).toBe("Changes against main");
    expect(rangeSaid(COMMIT)).toBe("Commit 4e1a9c2");
    expect(rangeSaid({ type: "between", from: "main", to: "HEAD" })).toBe("Changes in main..HEAD");
  });

  it("against a branch is read again with the working tree, which does not take its place", async () => {
    await refresh();
    await showRangeChanges(BASE);
    fake.inRange = [changed("src/export/csv.ts")];
    await refresh();
    expect(files.changed.map((file) => file.path)).toContain("src/lib.rs");
    expect(listed().map((file) => file.path)).toEqual(["src/export/csv.ts"]);
    expect(files.diff?.lines[0].text).toBe("+ src/export/csv.ts");
    expect(fake.rangeCalls.filter((call) => call.method === "status")).toHaveLength(2);
  });

  it("of a commit is not read again when the working tree moves", async () => {
    await refresh();
    await showRangeChanges(COMMIT);
    await refresh();
    expect(listed().map((file) => file.path)).toEqual(["src/export/csv.ts", "src/export/download.ts"]);
    expect(fake.rangeCalls.filter((call) => call.method === "status")).toHaveLength(1);
  });

  it("gives way to a lines search, and a range shown during one lists paths", async () => {
    await refresh();
    await showRangeChanges(BASE);
    setMode("lines");
    await Promise.resolve();
    expect(files.range).toBeNull();
    expect(files.mode).toBe("lines");

    await showRangeChanges(COMMIT);
    expect(files.range).toEqual(COMMIT);
    expect(files.mode).toBe("files");
  });

  it("drops the lines search's text when a range is shown during one", async () => {
    await refresh();
    fake.inRange = [changed("src/lib.rs")];
    setMode("lines");
    setQuery("fn main");
    await showRangeChanges(COMMIT);
    expect(files.mode).toBe("files");
    expect(files.query).toBe("");
    expect(filtering()).toBe(false);
    expect(files.selected).toBe("src/lib.rs");
  });

  it("goes back to the working tree's changes, keeping a file they list too", async () => {
    await refresh();
    fake.inRange = [changed("src/lib.rs"), changed("src/export/csv.ts")];
    await showRangeChanges(BASE);
    expect(files.selected).toBe("src/lib.rs");
    const diffs = fake.diffCalls;
    await leaveRange();
    expect(files.range).toBeNull();
    expect(listed().map((file) => file.path)).toContain("src/lib.rs");
    expect(files.selected).toBe("src/lib.rs");
    expect(fake.diffCalls).toBe(diffs + 1);
    expect(views()).toContain("content");

    await showRangeChanges(COMMIT);
    await select("src/export/csv.ts");
    await leaveRange();
    expect(files.selected).toBeNull();
    expect(files.diff).toBeNull();
  });

  it("gives way to the scope, a file shown from elsewhere, and a new project", async () => {
    await refresh();
    await showRangeChanges(BASE);
    await setScope("all");
    expect(files.range).toBeNull();

    await showRangeChanges(BASE);
    await showDiff("src/lib.rs", null);
    expect(files.range).toBeNull();
    expect(files.selected).toBe("src/lib.rs");

    await showRangeChanges(BASE);
    clear();
    expect(files.range).toBeNull();
    expect(files.inRange).toEqual([]);
  });

  it("says why it could not be read, and the way back clears that", async () => {
    await refresh();
    fake.rangeFail = "main is not a commit here";
    await showRangeChanges(BASE);
    expect(files.error).toContain("main is not a commit here");
    expect(listed()).toEqual([]);
    expect(files.selected).toBeNull();
    await leaveRange();
    expect(files.error).toBeNull();
    expect(listed()).toHaveLength(3);
  });
});

describe("selection", () => {
  it("loads the diff for a changed file", async () => {
    await refresh();
    await select("src/lib.rs");
    expect(files.diff?.lines.length).toBeGreaterThan(0);
    expect(effectiveView()).toBe("diff");
  });

  it("loads content too, so switching view needs no round trip", async () => {
    await refresh();
    await select("src/lib.rs");
    expect(files.content?.lines).toEqual(["one", "two"]);
  });

  // Widening the scope must never land you on an empty pane.
  it("falls back to content for a file with no diff", async () => {
    await refresh();
    await setScope("all");
    await select("Cargo.toml");

    expect(files.view).toBe("diff");
    expect(effectiveView()).toBe("content");
    expect(files.diff).toBeNull();
  });

  // A deleted file has a diff but nothing left to read.
  it("asks for no content for a deleted file", async () => {
    await refresh();
    await select("gone.rs");
    expect(files.diff).not.toBeNull();
    expect(files.content).toBeNull();
  });

  it("is null when nothing is selected", () => {
    expect(selectedEntry()).toBeNull();
  });

  it("is null when the selection is not in the current list", async () => {
    await refresh();
    files.selected = "nope/missing.rs";
    expect(selectedEntry()).toBeNull();
  });
});

describe("canDiff", () => {
  it("is true for a changed text file", async () => {
    await refresh();
    await select("src/lib.rs");
    expect(canDiff(selectedEntry())).toBe(true);
  });

  it("is false for an unchanged file", async () => {
    await refresh();
    await setScope("all");
    await select("Cargo.toml");
    expect(canDiff(selectedEntry())).toBe(false);
  });

  it("is false for a binary file", () => {
    expect(canDiff({ path: "a.png", status: "M", binary: true })).toBe(false);
  });

  it("is false with nothing selected", () => {
    expect(canDiff(null)).toBe(false);
  });
});

describe("view", () => {
  it("switches to content and back", async () => {
    await refresh();
    await select("src/lib.rs");

    setView("content");
    expect(effectiveView()).toBe("content");
    setView("diff");
    expect(effectiveView()).toBe("diff");
  });

  it("toggles", async () => {
    await refresh();
    await select("src/lib.rs");
    toggleView();
    expect(effectiveView()).toBe("content");
    toggleView();
    expect(effectiveView()).toBe("diff");
  });

  // A Markdown document has a third view, the document as a reader sees
  // it, and opens on it when there is no diff to open on.
  it("renders a Markdown file, first when it has no diff", async () => {
    fake.status = [
      { path: "docs/plan.md", status: "M", add: 1, del: 1, binary: false },
      { path: "src/lib.rs", status: "M", add: 1, del: 1, binary: false },
    ];
    fake.fileList = ["docs/plan.md", "README.md", "src/lib.rs"];
    await refresh();
    await select("docs/plan.md");
    expect(canRender(selectedEntry())).toBe(true);
    expect(views()).toEqual(["diff", "content", "rendered"]);
    expect(effectiveView()).toBe("diff");
    toggleView();
    expect(effectiveView()).toBe("content");
    toggleView();
    expect(effectiveView()).toBe("rendered");
    toggleView();
    expect(effectiveView()).toBe("diff");

    await setScope("all");
    await select("README.md");
    expect(views()).toEqual(["content", "rendered"]);
    expect(effectiveView()).toBe("rendered");
    setView("content");
    expect(effectiveView()).toBe("content");

    // Rendered is remembered for the next document, and falls to the diff
    // of a file that has none of that.
    setView("rendered");
    await select("src/lib.rs");
    expect(effectiveView()).toBe("diff");
    await select("docs/plan.md");
    expect(effectiveView()).toBe("rendered");
  });

  it("shows a binary image or PDF as a picture, and not a deleted one", () => {
    expect(isPicture({ path: "shots/a.png", status: "A", binary: true })).toBe(
      true,
    );
    expect(
      isPicture({ path: "docs/plan.PDF", status: "M", binary: true }),
    ).toBe(true);
    // Of an unchanged file the listing does not say, but its content does.
    expect(isPicture({ path: "shots/a.png", status: null })).toBe(false);
    files.selected = "shots/a.png";
    files.content = { lines: [], binary: true, truncated: false };
    expect(isPicture({ path: "shots/a.png", status: null })).toBe(true);
    expect(isPicture({ path: "shots/b.png", status: null })).toBe(false);
    expect(isPicture({ path: "shots/a.png", status: "D", binary: true })).toBe(
      false,
    );
    expect(isPicture({ path: "blob.bin", status: "A", binary: true })).toBe(
      false,
    );
    expect(isPicture({ path: "icon.svg", status: "M", binary: false })).toBe(
      false,
    );
    expect(
      canRender({ path: "docs/plan.md", status: "D", binary: false }),
    ).toBe(false);
    expect(canRender({ path: "docs/plan.txt", status: null })).toBe(false);
  });

  it("names a file of the tree where it is on the machine", () => {
    expect(absolute("docs/plan.md")).toBe(`${ROOT}/docs/plan.md`);
    workspace.active = null;
    expect(absolute("docs/plan.md")).toBeNull();
  });
});

describe("folder state", () => {
  const dir = (path: string, hasChange: boolean) => ({ path, hasChange });

  // The default that makes the all-files scope usable.
  it("opens a folder that holds a change and shuts one that does not", () => {
    expect(isOpen(dir("src", true))).toBe(true);
    expect(isOpen(dir("docs", false))).toBe(false);
  });

  it("lets you shut a folder the default opened", () => {
    toggleDir(dir("src", true));
    expect(isOpen(dir("src", true))).toBe(false);
  });

  it("keeps a folder you shut shut when a change lands inside it", () => {
    toggleDir(dir("docs", false));
    toggleDir(dir("docs", false));
    expect(isOpen(dir("docs", false))).toBe(false);
    expect(isOpen(dir("docs", true))).toBe(false);
  });

  it("keeps the folds of each project across a switch and a restart", () => {
    clear();
    toggleDir(dir("src", true));

    workspace.active = "/other";
    clear();
    expect(isOpen(dir("src", true))).toBe(true);

    workspace.active = ROOT;
    clear();
    expect(isOpen(dir("src", true))).toBe(false);

    // A restart starts with nothing in memory and reads what was kept.
    files.collapsed.clear();
    clear();
    expect(isOpen(dir("src", true))).toBe(false);
  });

  it("reads kept folds leniently, ignoring what it does not know", () => {
    localStorage.setItem(
      "chord.folds",
      JSON.stringify({
        [ROOT]: { open: ["docs", 4], closed: ["src"], sorted: true },
        "/broken": 5,
      }),
    );
    clear();
    expect(isOpen(dir("docs", false))).toBe(true);
    expect(isOpen(dir("src", true))).toBe(false);
  });

  it("holds the fold of a compressed row when the tree shows it apart", () => {
    clear();
    const entry = (path: string) => ({ path, status: "M" });
    const [row] = buildTree([entry("a/b/c.ts")]);
    expect(row.name).toBe("a/b");
    toggleDir(row);

    const [apart] = buildTree([entry("a/b/c.ts"), entry("a/d.ts")]);
    expect(apart.path).toBe("a");
    expect(isOpen(apart)).toBe(false);
    const [deeper] = buildTree([entry("a/b/c/e.ts")]);
    expect(isOpen(deeper)).toBe(false);
  });

  it("shows the way to a selected file without forgetting the fold", async () => {
    await refresh();
    toggleDir(dir("src", true));
    await select("src/cache/mod.rs");
    expect(isOpen(dir("src", true))).toBe(true);

    deselect();
    expect(isOpen(dir("src", true))).toBe(false);
  });

  it("keeps the fold of a folder another branch has, for a while", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    try {
      const day = 24 * 60 * 60 * 1000;
      const listing = async () => {
        clear();
        await refresh();
        await setScope("all");
      };
      vi.setSystemTime(0);
      clear();
      toggleDir(dir("src", true));
      toggleDir(dir("old", false));
      await refresh();
      await setScope("all");
      expect(files.collapsed.has("src")).toBe(true);
      expect(files.expanded.has("old")).toBe(true);

      // Back on a branch that has the folder, the clock starts over.
      vi.setSystemTime(20 * day);
      fake.fileList = [...fake.fileList, "old/notes.md"];
      await listing();
      fake.fileList = fake.fileList.filter((path) => path !== "old/notes.md");
      vi.setSystemTime(40 * day);
      await listing();
      vi.setSystemTime(69 * day);
      await listing();
      expect(files.expanded.has("old")).toBe(true);
      expect(localStorage.getItem("chord.folds")).toContain("old");

      vi.setSystemTime(70 * day);
      await listing();
      expect(files.collapsed.has("src")).toBe(true);
      expect(files.expanded.has("old")).toBe(false);
      expect(localStorage.getItem("chord.folds")).not.toContain("old");
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps the latest folds of a project and lets the oldest go", () => {
    for (let index = 0; index < 510; index += 1) toggleDir(dir(`dir${index}`, true));
    expect(files.collapsed.size).toBe(500);
    expect(files.collapsed.has("dir9")).toBe(false);
    expect(files.collapsed.has("dir10")).toBe(true);
    expect(files.collapsed.has("dir509")).toBe(true);
    const kept = JSON.parse(localStorage.getItem("chord.folds") ?? "{}");
    expect(kept[ROOT].closed).toHaveLength(500);

    // Choosing an old fold again makes it the latest.
    toggleDir(dir("dir10", false));
    toggleDir(dir("dir10", true));
    for (let index = 510; index < 600; index += 1) toggleDir(dir(`dir${index}`, true));
    expect(files.collapsed.has("dir10")).toBe(true);
    expect(files.collapsed.has("dir11")).toBe(false);
  });

  it("opens every folder on the way to a selected file", async () => {
    await refresh();
    await select("src/cache/mod.rs");
    expect(isOpen(dir("src", false))).toBe(true);
    expect(isOpen(dir("src/cache", false))).toBe(true);
  });

  it("reopens a folder you had shut, so a selection is never hidden", () => {
    toggleDir(dir("src", true));
    reveal("src/cache/mod.rs");
    expect(isOpen(dir("src", true))).toBe(true);
  });
});

describe("clear", () => {
  it("forgets everything when the project changes", async () => {
    await refresh();
    await select("src/lib.rs");
    toggleDir({ path: "src", hasChange: true });

    workspace.active = "/other";
    clear();
    expect(listed()).toHaveLength(0);
    expect(files.selected).toBeNull();
    expect(files.diff).toBeNull();
    expect(files.scope).toBe("changed");
    expect(files.expanded.size).toBe(0);
    expect(files.collapsed.size).toBe(0);
  });
});

describe("basename", () => {
  it("takes the last segment", () => {
    expect(basename("src/cache/mod.rs")).toBe("mod.rs");
  });

  it("leaves a bare filename alone", () => {
    expect(basename("Cargo.toml")).toBe("Cargo.toml");
  });
});

describe("previewing the kinds besides Markdown", () => {
  const html = async () => {
    fake.status = [
      { path: "page.html", status: "M", add: 1, del: 1, binary: false },
      { path: "main.rs", status: "M", add: 1, del: 1, binary: false },
      { path: "other.html", status: "M", add: 1, del: 1, binary: false },
    ];
    await refresh();
    await select("page.html");
  };

  it("cycles the diff, the source and the preview of an HTML file", async () => {
    await html();
    expect(views()).toEqual(["diff", "content", "rendered"]);
    expect(effectiveView()).toBe("diff");
    toggleView();
    expect(effectiveView()).toBe("content");
    toggleView();
    expect(effectiveView()).toBe("rendered");
    toggleView();
    expect(effectiveView()).toBe("diff");
  });

  it("shows the source again on a file closed and opened again", async () => {
    await html();
    setView("rendered");
    deselect();
    await select("page.html");
    expect(effectiveView()).toBe("diff");
  });

  it("shows the source again on another file, and on the same file reopened", async () => {
    await html();
    setView("rendered");
    await select("other.html");
    expect(effectiveView()).toBe("diff");
    await select("page.html");
    expect(effectiveView()).toBe("diff");
  });
});
