import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  nameRequested,
  notified,
  projectFor,
  mentionOpener,
  referenced,
  relativeTo,
  resetHeld,
  diffRequested,
  showRequested,
  switched,
  terminalRequested,
  within,
} from "$lib/show.svelte";
import {
  create,
  located,
  reset as resetSessions,
  select,
  sessions,
  started,
} from "$lib/sessions.svelte";
import {
  followedWorktree,
  reset as resetWorkspace,
  viewingLabel,
  watchRoot,
  workspace,
} from "$lib/workspace.svelte";
import { exitReview, layout } from "$lib/layout.svelte";
import { projects, resetProjects } from "$lib/projects.svelte";

const shown: unknown[][] = [];
const diffed: unknown[][] = [];
const shells: unknown[][] = [];
const unshown: unknown[][] = [];
/** The worktrees git lists for a project, as the core answers. */
const listed: string[] = [];
/** The root the pane watched each time the opening waited for its tree. */
const settledOn: (string | null)[] = [];
vi.mock("$lib/files.svelte", () => ({
  showRange: async (...args: unknown[]) => {
    shown.push(args);
  },
  showDiff: async (...args: unknown[]) => {
    diffed.push(args);
  },
  cannotShow: (...args: unknown[]) => {
    unshown.push(args);
  },
  settled: async () => {
    settledOn.push(watchRoot());
  },
}));
vi.mock(import("$lib/terminals.svelte"), async (importOriginal) => {
  const actual = await importOriginal();
  return {
    ...actual,
    create: ((...args: unknown[]) => {
      shells.push(args);
      return null;
    }) as unknown as typeof actual.create,
  };
});
vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    async setWindowTitle() {},
    async projectInfo(path: string) {
      return { path, name: path, repository: path, isGit: true };
    },
    async ptyCwd() {
      return null;
    },
    async worktrees() {
      return listed.map((path) => ({ path, name: path.split("/").pop()! }));
    },
  }),
}));

const repo = (path: string) => ({
  path,
  name: path.split("/").pop()!,
  repository: path,
  isGit: true,
});

/** Lets an opening started without being awaited run to its end. */
const landed = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  shown.length = 0;
  diffed.length = 0;
  shells.length = 0;
  unshown.length = 0;
  settledOn.length = 0;
  listed.length = 0;
  layout.mode = "working";
  resetHeld();
  resetWorkspace();
  resetSessions();
  resetProjects();
  localStorage.clear();
});

describe("where a place is", () => {
  it("knows what is under a root, on either separator", () => {
    expect(within("/a/b/c.rs", "/a/b")).toBe(true);
    expect(within("/a/b", "/a/b")).toBe(true);
    expect(within("/a/bc/d.rs", "/a/b")).toBe(false);
    // A `..` in the text is not under what the text starts with.
    expect(within("/a/b/../../etc/passwd", "/a/b")).toBe(false);
    expect(within("/a/b/./c.rs", "/a/b")).toBe(false);
    expect(within("C:\\p\\x.ts", "C:\\p")).toBe(true);
    expect(relativeTo("/a/b/src/c.rs", "/a/b/")).toBe("src/c.rs");
    expect(relativeTo("C:\\p\\src\\x.ts", "C:\\p")).toBe("src/x.ts");
    expect(relativeTo("/elsewhere/c.rs", "/a/b")).toBeNull();
  });

  it("picks the deepest open project the request is under", () => {
    workspace.open.push(
      repo("/home/ada/dev"),
      repo("/home/ada/dev/demo"),
      repo("/other"),
    );
    const request = {
      path: "/home/ada/dev/demo/src/a.rs",
      from: 1,
      to: 1,
      note: null,
      cwd: "/home/ada/dev/demo",
      session: null,
    };
    expect(projectFor(request)).toBe("/home/ada/dev/demo");
    expect(
      projectFor({ ...request, path: "/nowhere/a.rs", cwd: "/nowhere" }),
    ).toBeNull();
  });
});

describe("showing a place", () => {
  it("brings the project forward and opens the file relative to it", async () => {
    workspace.open.push(repo("/one"), repo("/two"));
    workspace.active = "/one";
    await showRequested({
      path: "/two/src/a.rs",
      from: 3,
      to: 5,
      note: "Here.",
      cwd: "/two",
      session: null,
    });
    expect(workspace.active).toBe("/two");
    expect(shown).toEqual([["src/a.rs", 3, 5, "Here."]]);
  });

  // What the agent asks to show brings its project forward, which is no
  // use of it by the user: the order of the projects stays as it was.
  it("leaves when the user last used either project as it was", async () => {
    workspace.open.push(repo("/one"), repo("/two"), repo("/three"));
    workspace.active = "/one";
    projects.used = { "/one": 3000, "/two": 1000 };
    await showRequested({ path: "/two/a.rs", from: 1, to: 1, note: null, cwd: "/two", session: null });
    await diffRequested({ path: "/three/a.rs", note: null, cwd: "/three", session: null });
    terminalRequested({ command: "ls", cwd: "/two", session: null });
    expect(workspace.active).toBe("/two");
    expect(projects.used).toEqual({ "/one": 3000, "/two": 1000 });
  });

  it("opens a diff the same way, relative to the project", async () => {
    workspace.open.push(repo("/one"), repo("/two"));
    workspace.active = "/one";
    await diffRequested({
      path: "/two/src/a.rs",
      note: "The rename.",
      cwd: "/two",
      session: null,
    });
    expect(workspace.active).toBe("/two");
    expect(diffed).toEqual([["src/a.rs", "The rename.", null]]);
    // The tree of the project brought forward was waited for.
    expect(settledOn).toEqual(["/two"]);
    await diffRequested({
      path: "/elsewhere/a.rs",
      note: null,
      cwd: "/elsewhere",
      session: null,
    });
    expect(diffed).toHaveLength(1);
  });

  // A lead's diff of a file a sub-session committed in its own worktree:
  // the pane reads that worktree, and the commit named is what is shown.
  it("opens a file in another session's worktree from that worktree", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const tree = "/one/.claude/worktrees/fix";
    listed.push(tree);
    await diffRequested({
      path: `${tree}/src/a.rs`,
      note: "The fix.",
      cwd: "/one",
      session: null,
      root: tree,
      commit: "dac43e15",
    });
    expect(watchRoot()).toBe(tree);
    // Named as the checkout held for the call, not one the session is in.
    expect(viewingLabel()).toBe("Showing worktree fix");
    expect(followedWorktree()).toBeNull();
    expect(settledOn).toEqual([tree]);
    expect(diffed).toEqual([["src/a.rs", "The fix.", "dac43e15"]]);

    // A file of the project's own checkout lets the worktree go.
    await showRequested({ path: "/one/src/b.rs", from: 2, to: 2, note: null, cwd: "/one", session: null, root: "/one" });
    expect(watchRoot()).toBe("/one");
    expect(shown).toEqual([["src/b.rs", 2, 2, null]]);
  });

  it("lets the followed worktree go when the session on screen changes", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    select(a.key);
    listed.push("/one/.claude/worktrees/fix");
    await diffRequested({
      path: "/one/.claude/worktrees/fix/a.rs",
      note: null,
      cwd: "/one",
      session: a.token,
      root: "/one/.claude/worktrees/fix",
    });
    expect(watchRoot()).toBe("/one/.claude/worktrees/fix");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    select(b.key);
    expect(watchRoot()).toBe("/one");
  });

  // A checkout outside the project is not taken in: the viewer says the
  // file cannot be shown rather than standing empty.
  it("says why when the file's checkout is outside the project", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    await diffRequested({
      path: "/elsewhere/a.rs",
      note: null,
      cwd: "/one",
      session: null,
      root: "/elsewhere",
    });
    expect(watchRoot()).toBe("/one");
    expect(diffed).toEqual([]);
    expect(unshown).toEqual([
      ["/elsewhere/a.rs", "elsewhere is not a worktree of one, so this file can't be shown here."],
    ]);
  });

  // Only the project's own checkouts are followed: not a folder above it,
  // not a path that climbs out with `..`, not a folder under it git does
  // not list as a worktree.
  it("follows only the project's repository and its worktrees", async () => {
    workspace.open.push(repo("/home/ada/one"));
    workspace.active = "/home/ada/one";
    for (const root of ["/home/ada", "/home/ada/one/../../elsewhere", "/home/ada/one/vendor/lib"]) {
      await diffRequested({
        path: `${root}/a.rs`,
        note: null,
        cwd: "/home/ada/one",
        session: null,
        root,
      });
      expect(watchRoot()).toBe("/home/ada/one");
    }
    expect(diffed).toEqual([]);
    expect(unshown).toHaveLength(3);

    // A session's worktree is the project's, listed by git or not yet.
    const a = create("/home/ada/one");
    started(a.key, "pty-1", "s1");
    const b = create("/home/ada/one");
    b.worktree = "/home/ada/one/.claude/worktrees/side";
    select(a.key);
    await diffRequested({
      path: "/home/ada/one/.claude/worktrees/side/a.rs",
      note: null,
      cwd: "/home/ada/one",
      session: null,
      root: "/home/ada/one/.claude/worktrees/side",
    });
    expect(watchRoot()).toBe("/home/ada/one/.claude/worktrees/side");
    expect(diffed).toEqual([["a.rs", null, null]]);
  });

  // The editor edits the session's own checkout: a file of another
  // worktree is not opened under it, and the viewer says why.
  it("does not follow another worktree while editing", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    listed.push("/one/.claude/worktrees/fix");
    layout.mode = "editing";
    await diffRequested({
      path: "/one/.claude/worktrees/fix/a.rs",
      note: null,
      cwd: "/one",
      session: null,
      root: "/one/.claude/worktrees/fix",
    });
    expect(watchRoot()).toBe("/one");
    expect(workspace.viewing).toBeNull();
    expect(unshown).toEqual([
      [
        "/one/.claude/worktrees/fix/a.rs",
        "This file is in the worktree fix, and the editor works in this session's checkout. Leave editor mode to see it there.",
      ],
    ]);
  });

  // The held checkout lasts while the viewer is open in agent mode.
  it("reads its own checkout again once the viewer is left", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    listed.push("/one/.claude/worktrees/fix");
    await diffRequested({
      path: "/one/.claude/worktrees/fix/a.rs",
      note: null,
      cwd: "/one",
      session: null,
      root: "/one/.claude/worktrees/fix",
    });
    expect(watchRoot()).toBe("/one/.claude/worktrees/fix");
    exitReview();
    expect(watchRoot()).toBe("/one");
    expect(viewingLabel()).toBeNull();
  });

  it("does nothing for a file outside every open project", async () => {
    workspace.open.push(repo("/one"));
    await showRequested({
      path: "/elsewhere/a.rs",
      from: 1,
      to: 1,
      note: null,
      cwd: "/elsewhere",
      session: null,
    });
    expect(shown).toEqual([]);
  });

  // A reference in the output is relative to where the agent runs.
  it("takes a clicked reference against the session's directory", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const session = create("/one");
    started(session.key, "pty-1", "s1");
    referenced(session.key, "src/b.rs", 12);
    await landed();
    expect(shown).toEqual([["src/b.rs", 12, 12, null]]);
  });

  // A mention opens only what is in the session's project, its `..`
  // walked first.
  it("opens a mentioned file inside the project, and none outside it or a folder", () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const session = create("/one");
    started(session.key, "pty-1", "s1");
    expect(mentionOpener(session.key, "src/b.rs")).not.toBeNull();
    expect(mentionOpener(session.key, "src/../b.rs")).not.toBeNull();
    expect(mentionOpener(session.key, "../../.ssh/config")).toBeNull();
    expect(mentionOpener(session.key, "/elsewhere/a.rs")).toBeNull();
    expect(mentionOpener(session.key, "docs/")).toBeNull();
  });
});

// What an agent asks to open is for its own session: held while the user
// looks at another, opened when they switch to it.
describe("a call from a session the user is not looking at", () => {
  const place = (session: string, path = "/one/src/a.rs") => ({
    path,
    from: 3,
    to: 5,
    note: "Here.",
    cwd: "/one",
    session,
  });

  it("opens at once from the session on screen", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    await showRequested(place(a.token));
    expect(shown).toEqual([["src/a.rs", 3, 5, "Here."]]);
  });

  it("holds a show until the user switches to the session", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    await showRequested(place(a.token));
    expect(shown).toEqual([]);
    select(a.key);
    switched(a.key);
    await landed();
    expect(shown).toEqual([["src/a.rs", 3, 5, "Here."]]);
    // Opened once: switching again opens nothing more.
    switched(a.key);
    await landed();
    expect(shown).toHaveLength(1);
  });

  it("keeps only the latest call, of whichever kind", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    await showRequested(place(a.token));
    await diffRequested({
      path: "/one/src/b.rs",
      note: "The rename.",
      cwd: "/one",
      session: a.token,
    });
    select(a.key);
    switched(a.key);
    await landed();
    expect(shown).toEqual([]);
    expect(diffed).toEqual([["src/b.rs", "The rename.", null]]);
  });

  it("holds a terminal the same way, and brings the project forward with it", async () => {
    workspace.open.push(repo("/one"), repo("/two"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    workspace.active = "/two";
    const b = create("/two");
    started(b.key, "pty-2", "s2");
    terminalRequested({ command: "npm run dev", cwd: "/one", session: a.token });
    expect(shells).toEqual([]);
    expect(workspace.active).toBe("/two");
    select(a.key);
    switched(a.key);
    expect(shells).toEqual([[{ project: "/one", session: a.key }, "npm run dev"]]);
    expect(workspace.active).toBe("/one");
  });

  it("gives the terminal to the session its token names, and one from no session the window knows to what is on screen", () => {
    workspace.open.push(repo("/one"), repo("/two"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    terminalRequested({ command: "npm run dev", cwd: "/one", session: a.token });
    expect(shells).toEqual([[{ project: "/one", session: a.key }, "npm run dev"]]);
    shells.length = 0;
    // An agent run outside the app, in the project with a session on
    // screen, and in one with none.
    terminalRequested({ command: "make", cwd: "/one", session: null });
    expect(shells).toEqual([[{ project: "/one", session: a.key }, "make"]]);
    shells.length = 0;
    terminalRequested({ command: "vite", cwd: "/two", session: null });
    expect(workspace.active).toBe("/two");
    expect(shells).toEqual([[{ project: "/two", session: null }, "vite"]]);
  });

  it("holds a call from a session by its token, in whichever open project it works", async () => {
    workspace.open.push(repo("/one"), repo("/one/sub"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    await located(a.key, "/one/sub");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    await showRequested({ ...place(a.token, "/one/sub/src/a.rs"), cwd: "/one/sub" });
    expect(shown).toEqual([]);
    select(a.key);
    switched(a.key);
    await landed();
    expect(shown).toHaveLength(1);
  });

  // A token no row answers to, stale or made up, is from no session the
  // window knows, wherever the call runs: its line lands on no row and what
  // it asks to open opens at once.
  it("places a call naming a token no row has on no session, and opens it at once", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    await located(a.key, "/one/.claude/worktrees/w");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    notified({ text: "Done", cwd: "/one", session: "stale-or-forged-token" });
    notified({ text: "Done", cwd: "/one/.claude/worktrees/w", session: "stale-or-forged-token" });
    expect(sessions.all.map((session) => session.note)).toEqual([null, null]);
    await showRequested({
      ...place("stale-or-forged-token", "/one/.claude/worktrees/w/src/a.rs"),
      cwd: "/one/.claude/worktrees/w",
    });
    expect(shown).toHaveLength(1);
    terminalRequested({ command: "ls", cwd: "/one", session: "stale-or-forged-token" });
    expect(shells).toHaveLength(1);
  });

  // An agent's id is not a session's name: the tools answer with ids and
  // the sessions pane shows them, so a call naming one is from no session,
  // whichever of these tools it is.
  it("places a call naming an agent's id on no session, and opens it at once", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    select(b.key);
    notified({ text: "Done", cwd: "/one", session: "s1" });
    expect(sessions.all.map((session) => session.note)).toEqual([null, null]);
    await showRequested(place("s1"));
    expect(shown).toHaveLength(1);
    await diffRequested({ path: "/one/src/b.rs", note: null, cwd: "/one", session: "s1" });
    expect(diffed).toHaveLength(1);
    terminalRequested({ command: "ls", cwd: "/one", session: "s1" });
    expect(shells).toEqual([[{ project: "/one", session: b.key }, "ls"]]);
    // Nothing waits on the session the id belongs to.
    select(a.key);
    switched(a.key);
    await landed();
    expect(shown).toHaveLength(1);
    expect(diffed).toHaveLength(1);
  });

  it("names the calling conversation's row by its token, and no row for a call from none or outside every project", () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one", null, "claude-code", null, null, null, null, undefined, "integrated");
    const b = create("/one", null, "claude-code", null, null, null, null, undefined, "integrated");
    nameRequested({ name: "Plan the release", cwd: "/elsewhere", session: a.token });
    nameRequested({ name: "Plan the release", cwd: "/one", session: null });
    expect(sessions.all.map((session) => session.title)).toEqual([null, null]);
    nameRequested({ name: "Plan the release", cwd: "/one", session: b.token });
    expect(sessions.all.map((session) => session.title)).toEqual([null, "Plan the release"]);
  });

  it("places a call from a session that has stopped on no session, and opens it at once", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    const stopped = sessions.all.find((session) => session.key === a.key)!;
    stopped.status = "exited";
    notified({ text: "Done", cwd: "/one", session: a.token });
    expect(stopped.note).toBeNull();
    await showRequested({ ...place(a.token), cwd: "/one" });
    expect(shown).toHaveLength(1);
  });

  it("opens at once from no session the window knows", async () => {
    workspace.open.push(repo("/one"), repo("/two"));
    workspace.active = "/two";
    const b = create("/two");
    started(b.key, "pty-2", "s2");
    await showRequested(place("s9"));
    expect(shown).toEqual([["src/a.rs", 3, 5, "Here."]]);
    expect(workspace.active).toBe("/one");
  });

  // Each session the workbench starts names itself by its token in every
  // call, so a request naming none is from none of them: an agent run by
  // hand in the project's directory has the same tools, and its line
  // belongs on no row.
  it("places a nameless call on no session, and a session's own by its token", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    select(b.key);
    notified({ text: "Merged and verified", cwd: "/one", session: null });
    expect(sessions.all.map((session) => session.note)).toEqual([null, null]);
    await showRequested({ ...place("s9"), session: null });
    expect(shown).toEqual([["src/a.rs", 3, 5, "Here."]]);
    // A Codex session whose id is not known yet is no exception.
    const c = create("/one", null, "codex");
    started(c.key, "pty-3", null);
    notified({ text: "Tests green", cwd: "/one", session: null });
    expect(sessions.all.map((session) => session.note)).toEqual([null, null, null]);
    notified({ text: "Tests green", cwd: "/one", session: c.token });
    expect(sessions.all.map((session) => session.note)).toEqual([
      null,
      null,
      "Tests green",
    ]);
  });

  it("drops what a closed session held", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    await showRequested(place(a.token));
    resetSessions();
    switched(a.key);
    await landed();
    expect(shown).toEqual([]);
  });

  // A reference the user clicks is theirs, not the agent's: it opens now.
  it("opens a clicked reference at once whichever session it is in", async () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    const a = create("/one");
    started(a.key, "pty-1", "s1");
    const b = create("/one");
    started(b.key, "pty-2", "s2");
    referenced(a.key, "src/b.rs", 12);
    await landed();
    expect(shown).toEqual([["src/b.rs", 12, 12, null]]);
  });
});
