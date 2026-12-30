import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { tick } from "svelte";
import {
  render,
  screen,
  fireEvent,
  waitFor,
  within,
} from "@testing-library/svelte";
import SessionsPane from "$lib/panes/SessionsPane.svelte";
import ChangesPane from "$lib/panes/ChangesPane.svelte";
import {
  DEFAULT,
  focusPane,
  layout,
  returnFocus,
  togglePane,
} from "$lib/layout.svelte";
import { files, refresh, select as selectFile, treeSettled, clear as clearFiles } from "$lib/files.svelte";

/** Stands in for git. Reassigned per test rather than mocked per call. */
const fake = {
  killed: [] as string[],
  kill: async (id: string): Promise<void> => {
    fake.killed.push(id);
  },
  status: [] as {
    path: string;
    status: string;
    add: number;
    del: number;
    binary: boolean;
  }[],
  fileList: [] as string[],
  transcripts: [] as {
    id: string;
    title: string | null;
    modified: number;
    size: number;
  }[],
  codexTranscripts: [] as {
    id: string;
    title: string | null;
    modified: number;
    size: number;
  }[],
  hookInstalled: false,
  picked: 0,
  controls: [] as string[],
  /** The projects each history request asked for, in order. */
  read: [] as string[][],
};

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    // Continuing another machine's session: nothing waits, nothing is elsewhere.
    accountContinueChecks: async () => {
      throw new Error("That session is not on another machine");
    },
    accountContinue: async () => ({ outcome: "refused", lines: [] }),
    accountContinueCancel: async () => {},
    onAccountContinueProgress: async () => () => {},
    accountContinueClaim: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueUndo: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueForget: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueWaiting: async () => [],
    accountSessionsHere: async () => {},
    accountSessionsGone: async () => {},
    pickProject: async () => {
      fake.picked += 1;
      return null;
    },
    gitStatus: async () => fake.status,
    gitFiles: async () => fake.fileList,
    gitGrep: async (_root: string, query: string) => ({
      hits:
        query === ""
          ? []
          : [{ path: "src/lib.rs", line: 4, text: `found ${query} here` }],
      truncated: false,
    }),
    gitDiff: async () => ({
      lines: [{ kind: "hunk", text: "@@ -1,9 +1,12 @@", old: null, new: null }],
      binary: false,
      truncated: false,
    }),
    gitRangeStatus: async () => [],
    gitRangeDiff: async () => ({ lines: [], binary: false, truncated: false }),
    gitContent: async () => ({
      lines: ["use std::collections::HashMap;"],
      binary: false,
      truncated: false,
    }),
    gitWatch: async () => {},
    onGitChanged: async () => () => {},
    watchShown: async () => {},
    onShownChanged: async () => () => {},
    kill: async (id: string) => fake.kill(id),
    transcripts: async (_project: string, agent: string) =>
      agent === "claude-code" ? fake.transcripts : fake.codexTranscripts,
    transcriptsMany: async (projects: string[], agent: string) => {
      fake.read.push(projects);
      return projects.map(() =>
        agent === "claude-code" ? fake.transcripts : fake.codexTranscripts,
      );
    },
    hookStatus: async () => ({
      installed: fake.hookInstalled,
      settings: "",
      events: "",
    }),
    hookInstall: async () => ({ installed: true, settings: "", events: "" }),
    hookUninstall: async () => ({ installed: false, settings: "", events: "" }),
    windowControl: async (action: string) => {
      fake.controls.push(action);
    },
    openAppMenu: async () => {
      fake.controls.push("menu");
    },
    setWindowTitle: async () => {},
    projectInfo: async (path: string) => ({
      path,
      name: path,
      repository: path,
      isGit: true,
    }),
  }),
}));
// The pane starts a session through the same call as the palette, which is
// watched here while it does what it always does.
vi.mock("$lib/workspace.svelte", async (original) => {
  const actual = await original<typeof import("$lib/workspace.svelte")>();
  return { ...actual, startSession: vi.fn(actual.startSession) };
});
import { workspace, reset as resetWorkspace, startSession } from "$lib/workspace.svelte";
import { resetFolder } from "$lib/orchestratorFolder.svelte";
import { applyDetect, resetHarnesses } from "$lib/harness.svelte";
import {
  reset as resetSessions,
  create,
  loadRemembered,
  started,
  sessions,
  reopened,
  close as closeStore,
  byKey,
} from "$lib/sessions.svelte";
import { moveToEarlier, resetEarlier, takeFromEarlier } from "$lib/earlier.svelte";
import { reset as resetHook } from "$lib/hook.svelte";
import { remote, resetRemote } from "$lib/remote.svelte";
import { offered, pickResume, resetResume, resume } from "$lib/resume.svelte";
import { projects, resetProjects, touch } from "$lib/projects.svelte";
import { palette, paletteItems, pickItem, resetPalette } from "$lib/palette.svelte";
import { settings } from "$lib/settings.svelte";
import { conductor, resetConductor } from "$lib/conductor.svelte";
import { chordFor, describe as describeChord } from "$lib/keys.svelte";

import { adoptWorkflows, defaultWorkflow, reset as resetWorkflows } from "$lib/workflows.svelte";
import { resetSwitches, switches } from "$lib/switches.svelte";

beforeEach(() => {
  // A session follows no workflow here unless a test gives it one.
  resetWorkflows();
  resetSwitches();
  resetEarlier();
  vi.mocked(startSession).mockClear();
  resetRemote();
  resetResume();
  layout.sessions = DEFAULT.sessions;
  layout.changes = DEFAULT.changes;
  layout.review = DEFAULT.review;
  layout.tree = DEFAULT.tree;
  layout.sessionsChosen = true;
  layout.changesChosen = true;
  layout.sessionsForced = false;
  layout.changesForced = false;
  layout.agentHidden = false;
  layout.reviewTouched = false;
  layout.mode = "working";
  layout.focus = "agent";
  layout.width = 1600;
  layout.projectSort = "used";
  resetProjects();
  resetConductor();
  resetPalette();
  settings.open = false;

  files.scope = "changed";
  files.view = "diff";
  files.selected = null;
  files.expanded.clear();
  files.collapsed.clear();

  clearFiles();
  resetWorkspace();
  resetSessions();

  fake.status = [
    { path: "src/cache/mod.rs", status: "M", add: 18, del: 6, binary: false },
    { path: "src/lib.rs", status: "M", add: 2, del: 2, binary: false },
    { path: "src/token_cache.rs", status: "D", add: 0, del: 41, binary: false },
  ];
  fake.transcripts = [];
  fake.codexTranscripts = [];
  fake.hookInstalled = false;
  fake.read = [];
  resetHook();
  fake.fileList = [
    "Cargo.toml",
    "docs/architecture.md",
    "src/cache/eviction.rs",
    "src/cache/mod.rs",
    "src/cache/store.rs",
    "src/git/watcher.rs",
    "src/lib.rs",
    "src/main.rs",
  ];
  resetHarnesses();
  applyDetect(
    {
      id: "claude-code",
      path: "/usr/local/bin/claude",
      caps: null,
      fromLoginShell: true,
    },
    true,
  );
});

const repo = (path: string, name: string, isGit = true) => ({
  path,
  name,
  repository: isGit ? path : null,
  isGit,
});

const tree = () => screen.getByRole("tree");

/** The pane loads its own data now, so rendering is not the end of it. */
async function renderChanges() {
  render(ChangesPane);
  await waitFor(() =>
    expect(screen.getAllByRole("treeitem").length).toBeGreaterThan(0),
  );
}

/** Starts the session the palette offers as it stands, as Enter does. */
function startReady() {
  const ready = paletteItems().find((item) => item.kind === "ready")!;
  const outcome = pickItem(ready);
  if (outcome.type === "close") outcome.then();
}

const rowNames = () =>
  screen
    .getAllByRole("treeitem")
    .map((el) => el.querySelector(".name")!.textContent!.trim());

/** A transcript time, in seconds, an hour back and a little more for each step. */
const recent = (step = 0) => Math.floor(Date.now() / 1000) - 3600 - step;

describe("Pane shell", () => {
  it("takes focus when pointed at", async () => {
    render(SessionsPane);
    await fireEvent.pointerDown(
      screen.getByRole("region", { name: /projects/i }),
    );
    expect(layout.focus).toBe("sessions");
  });

  it("will not take focus while its pane is closed", async () => {
    // No project here, so the tree stays empty; focus is all this checks.
    togglePane("changes");
    render(ChangesPane);
    await fireEvent.pointerDown(
      screen.getByRole("region", { name: /changes/i }),
    );
    expect(layout.focus).toBe("agent");
  });
});

describe("SessionsPane", () => {
  it("lists nothing when no project is open, leaving the opening to the agent pane", () => {
    render(SessionsPane);
    expect(screen.queryAllByTestId("project-section")).toHaveLength(0);
    expect(screen.queryByText(/Open/)).toBeNull();
  });

  it("lists open projects with their sessions", () => {
    workspace.open.push(repo("/home/ada/dev/one", "one"));
    workspace.active = "/home/ada/dev/one";
    const session = create("/home/ada/dev/one");
    started(session.key, "pty-1", "session-1");

    render(SessionsPane);
    expect(screen.getByText("one")).toBeInTheDocument();
    // Nothing names it yet, so it reads as a new session, not by its number.
    expect(screen.getByText("New session")).toBeInTheDocument();
    // Nothing left for the row: one line, and the dot says what it is
    // doing, in words only for a screen reader.
    const row = screen.getByTestId("session-row");
    expect(row).not.toHaveClass("two");
    expect(row.querySelector(".second")).toBeNull();
    expect(row.querySelector(".state.told")).toHaveTextContent("running");
  });

  // The right pane is entirely git-based, so say so rather than sit there empty.
  it("flags a folder that is not a repository", () => {
    workspace.open.push(repo("/tmp/notes", "notes", false));
    workspace.active = "/tmp/notes";

    render(SessionsPane);
    expect(screen.getByText("no git")).toBeInTheDocument();
  });

  // With codex installed too, a project's new session asks in the palette,
  // which offers both agents, and every agent's outside sessions are one fold
  // of earlier sessions. No row says whose agent it is.
  it("offers both agents and tells their sessions apart", async () => {
    applyDetect(
      {
        id: "codex",
        path: "/usr/local/bin/codex",
        caps: null,
        fromLoginShell: true,
      },
      true,
    );
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const mine = create("/repo", null, "claude-code");
    started(mine.key, "pty-1", "session-1");
    fake.transcripts = [
      { id: "c1", title: "from a terminal", modified: recent(), size: 400 },
    ];
    fake.codexTranscripts = [
      { id: "x1", title: "Refactor billing", modified: recent(100), size: 400 },
    ];

    render(SessionsPane);
    expect(screen.queryByTestId("agent-tag")).toBeNull();
    // The project's own new session asks in the palette, on its defaults.
    await fireEvent.click(screen.getByTestId("project-new-session"));
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/repo" }]);
    expect(palette.ready).toBe(true);
    const ready = paletteItems().find((item) => item.kind === "ready")!;
    expect(ready.label).toBe("New session");
    expect(ready).toMatchObject({ detail: "Claude Code · in a terminal" });

    // Change offers a row per agent.
    pickItem(paletteItems().find((item) => item.kind === "change")!);
    expect(palette.ready).toBe(false);
    const options = paletteItems().filter((item) => item.kind === "choice");
    expect(options.map((option) => option.label)).toEqual(["Claude Code", "Codex"]);

    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 2"));

    const outcome = pickItem(options[1]);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all.at(-1)?.agent).toBe("codex");
    expect(layout.focus).toBe("agent");
    expect(screen.getByTestId("new-session")).toBeInTheDocument();

    // With nothing folded, the fold opens the list to resume from, every
    // agent's together.
    await fireEvent.click(screen.getByTestId("earlier-fold"));
    expect(resume.open).toBe(true);
    expect(resume.agent).toBeNull();
    expect(offered().map((entry) => entry.id)).toEqual(["c1", "x1"]);
    pickResume(offered()[1]);
    const resumed = sessions.all.at(-1)!;
    expect(resumed.agent).toBe("codex");
    expect(resumed.resumedFrom).toBe("x1");
    expect(resumed.title).toBeNull();
    expect(resume.open).toBe(false);
  });

  it("offers the project's workflow first in its own choice, marked as the palette marks it, and starts it", async () => {
    // Workflows are offered to pick only while agents and teams are off.
    switches.agents = false;
    applyDetect({ id: "codex", path: "/usr/local/bin/codex", caps: null, fromLoginShell: true }, true);
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    render(SessionsPane);
    const choices = () => paletteItems().filter((item) => item.kind === "choice");
    const change = () => pickItem(paletteItems().find((item) => item.kind === "change")!);
    const take = (outcome: ReturnType<typeof pickItem>) => {
      expect(outcome.type).toBe("close");
      if (outcome.type === "close") outcome.then();
    };

    // The defaults follow the workflow, and Change lists it first, marked
    // as the default.
    await fireEvent.click(screen.getByTestId("project-new-session"));
    expect(paletteItems().find((item) => item.kind === "ready")).toMatchObject({ detail: "Build and review · in a terminal" });
    change();
    expect(choices()[0]).toMatchObject({ label: "Build and review", end: "default" });
    expect(choices().map((item) => item.id)).toEqual(["workflow:Build and review", "agent:claude-code:terminal", "agent:codex:terminal"]);
    take(pickItem(choices()[0]));
    const started = sessions.all.at(-1)!;
    expect(started.workflow?.name).toBe("Build and review");
    expect(started.agent).toBe("claude-code");

    // The project's own choice of workflow says so.
    resetPalette();
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: { "/repo": "Build and review" } });
    await fireEvent.click(screen.getByTestId("project-new-session"));
    change();
    expect(choices()[0]).toMatchObject({ label: "Build and review", end: "project's workflow" });
    take(pickItem(choices()[2]));
    expect(sessions.all.at(-1)?.workflow).toBeNull();
    expect(sessions.all.at(-1)?.agent).toBe("codex");

    // Where the project follows none, only the agents are offered.
    resetPalette();
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: {} });
    await fireEvent.click(screen.getByTestId("project-new-session"));
    change();
    expect(choices().map((item) => item.id)).toEqual(["agent:claude-code:terminal", "agent:codex:terminal"]);
  });

  // The head's button and the project's own ask in the palette, which
  // knows the project with one open and offers its defaults. Enter on the
  // line starts the session, and the choice of agent sticks.
  it("asks for a new session in the palette from the keyboard and from the project's button", async () => {
    applyDetect(
      {
        id: "codex",
        path: "/usr/local/bin/codex",
        caps: null,
        fromLoginShell: true,
      },
      true,
    );
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    layout.focus = "sessions";

    render(SessionsPane);
    const nav = screen.getByTestId("sessions-nav");
    // The new-session button is the fourth stop: the sort and the menu on
    // the title's row, then the field and the button beside it.
    await fireEvent.keyDown(nav, { key: "Home" });
    for (let step = 0; step < 3; step += 1) await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getByTestId("new-session")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/repo" }]);
    expect(palette.ready).toBe(true);
    expect(sessions.all).toHaveLength(0);
    resetPalette();

    // The project's own button asks the same, and nothing starts until the
    // palette's answer.
    await fireEvent.click(screen.getByTestId("project-new-session"));
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/repo" }]);
    expect(sessions.all).toHaveLength(0);

    pickItem(paletteItems().find((item) => item.kind === "change")!);
    const codex = paletteItems().find((item) => item.id === "agent:codex:terminal")!;
    const outcome = pickItem(codex);
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0].agent).toBe("codex");
    // The choice sticks: the next ask offers it as the defaults.
    expect(sessions.preferred["/repo"]).toBe("codex");
    resetPalette();
    await fireEvent.click(screen.getByTestId("project-new-session"));
    expect(paletteItems().find((item) => item.kind === "ready")).toMatchObject({ detail: "Codex · in a terminal" });
    startReady();
    expect(sessions.all.at(-1)?.agent).toBe("codex");
    expect(sessions.all).toHaveLength(2);
  });

  // Nothing names a new session until it is given a title, and its row says
  // so in muted ink rather than by its number.
  it("reads a session with no name as New session, and one given a title by it", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const blank = create("/repo");
    started(blank.key, "pty-1", "session-1");
    const named = create("/repo");
    started(named.key, "pty-2", "session-2");
    named.title = "rename the cache";

    render(SessionsPane);
    const label = (key: string) =>
      document.querySelector<HTMLElement>(`[data-row="session:${key}"] [data-testid="session-row"] .label`)!;
    expect(label(blank.key)).toHaveTextContent("New session");
    expect(label(blank.key)).toHaveClass("unnamed");
    expect(label(named.key)).toHaveTextContent("rename the cache");
    expect(label(named.key)).not.toHaveClass("unnamed");
  });

  it("shows a session working, and one waiting for you", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const busy = create("/repo");
    started(busy.key, "pty-1", "session-1");
    busy.working = true;
    const done = create("/repo");
    started(done.key, "pty-2", "session-2");
    done.unread = true;

    render(SessionsPane);
    const row = (key: string) =>
      document.querySelector<HTMLElement>(`[data-row="session:${key}"] [data-testid="session-row"]`)!;
    expect(row(busy.key).querySelector(".dot")).toHaveClass("working");
    expect(row(busy.key)).toHaveTextContent("working");
    expect(row(done.key).querySelector(".dot")).toHaveClass("unread");
    expect(row(done.key)).toHaveTextContent("waiting for you");
  });

  // A session under another project is that project's work: picking it
  // brings the project forward, so the panes show what the session is doing.
  it("brings a session's project forward when the session is picked", async () => {
    workspace.open.push(repo("/one", "one"), repo("/two", "two"));
    workspace.active = "/one";
    const mine = create("/one");
    started(mine.key, "pty-1", "session-1");
    const theirs = create("/two");
    started(theirs.key, "pty-2", "session-2");
    sessions.active = mine.key;

    render(SessionsPane);
    await fireEvent.click(
      document.querySelector<HTMLElement>(`[data-row="session:${theirs.key}"] [data-testid="session-row"]`)!,
    );
    expect(workspace.active).toBe("/two");
    expect(sessions.active).toBe(theirs.key);
    expect(layout.focus).toBe("agent");
  });

  it("keeps an old starter out of Earlier while its child runs or stays on screen", async () => {
    workspace.open.push(repo("/starter", "starter"));
    workspace.active = "/starter";
    const starter = create("/starter");
    started(starter.key, "pty-1", "starter-1");
    starter.status = "dormant";
    starter.activeAt = Date.now() - 20 * 24 * 3600 * 1000;
    const kid = create("/starter");
    started(kid.key, "pty-2", "kid-1");
    conductor.startedBy[kid.key] = starter.token;
    touch("/starter", Date.now() - 1000);

    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("started-session")).toBeInTheDocument());
    expect(screen.queryByTestId("earlier-fold")).toBeNull();

    kid.status = "exited";
    await tick();
    expect(screen.getByTestId("started-session")).toBeInTheDocument();
    expect(screen.queryByTestId("earlier-fold")).toBeNull();
    sessions.active = null;
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1"));
  });

  // A session started by another hangs under its starter. Picking it goes
  // to the session, and the starter's project is the one used and drawn
  // on screen: the project it runs in, with nothing else under it, stays
  // under Inactive rather than coming up as an empty header.
  it("keeps a started session's own project under Inactive when it is picked", async () => {
    workspace.open.push(repo("/starter", "starter"), repo("/kid", "kid"), repo("/other", "other"));
    workspace.active = "/other";
    const own = create("/other");
    started(own.key, "pty-1", "own-1");
    const starter = create("/starter");
    started(starter.key, "pty-2", "starter-1");
    const kid = create("/kid");
    started(kid.key, "pty-3", "kid-1");
    conductor.startedBy[kid.key] = starter.token;
    sessions.active = own.key;
    touch("/other", Date.now() - 1000);
    touch("/starter", Date.now() - 5000);
    touch("/kid", Date.now() - 30 * 24 * 3600 * 1000);

    render(SessionsPane);
    const names = () =>
      [...document.querySelectorAll<HTMLElement>("[data-row^='project:'] .name")].map((name) => name.textContent);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toHaveTextContent("Inactive 1 project"));
    expect(names()).toEqual(["other", "starter"]);

    await fireEvent.click(screen.getByTestId("started-session"));
    expect(sessions.active).toBe(kid.key);
    expect(workspace.active).toBe("/kid");
    expect(Date.now() - projects.used["/starter"]).toBeLessThan(1000);
    expect(Date.now() - projects.used["/kid"]).toBeGreaterThan(24 * 3600 * 1000);
    await tick();
    expect(names()).toEqual(["other", "starter"]);
    expect(screen.getByTestId("inactive-fold")).toHaveTextContent("Inactive 1 project");
    expect(document.querySelector(`[data-row="session:${kid.key}"]`)).toHaveClass("on");
  });

  // A project whose only session hangs under a starter elsewhere has no
  // session drawn under it. A click on its header shows it with none, as
  // the project on screen with its past sessions, and does not bring up the
  // started session, which would leave it an empty header while the
  // starter's project is the one on screen.
  it("shows a project whose only session hangs elsewhere with none when its header is clicked", async () => {
    workspace.open.push(repo("/starter", "starter"), repo("/kid", "kid"));
    workspace.active = "/starter";
    const old = Math.floor(Date.now() / 1000) - 3 * 24 * 3600;
    fake.transcripts = [{ id: "gone-1", title: "earlier work", modified: old, size: 400 }];
    const gone = create("/kid");
    started(gone.key, "pty-0", "gone-1");
    closeStore(gone.key);
    const starter = create("/starter");
    started(starter.key, "pty-1", "starter-1");
    const kid = create("/kid");
    started(kid.key, "pty-2", "kid-1");
    conductor.startedBy[kid.key] = starter.token;
    sessions.active = starter.key;
    touch("/starter", Date.now() - 5000);
    touch("/kid", Date.now() - 1000);

    render(SessionsPane);
    const head = () => document.querySelector<HTMLElement>('[data-row="project:/kid"]')!;
    await waitFor(() => expect(head()).not.toBeNull());
    await fireEvent.click(head().querySelector<HTMLElement>("button.project-row")!);
    expect(workspace.active).toBe("/kid");
    expect(sessions.active).toBeNull();
    await tick();
    expect(head()).toHaveClass("on");
    expect(document.querySelector('[data-row="project:/starter"]')).not.toHaveClass("on");
    expect(head()).toHaveClass("marked");
    await fireEvent.click(await within(head().closest("section")!).findByTestId("earlier-fold"));
    await waitFor(() => expect(within(head().closest("section")!).getByTestId("past-session")).toHaveTextContent("earlier work"));
  });

  // With that started session on screen, everything that follows the
  // project on screen follows the starter's: its header is marked, and its
  // past sessions and its fold of earlier ones stand under it. Its own +
  // asks for a new session in it.
  it("follows the starter's project as the one on screen while its started session is", async () => {
    applyDetect({ id: "codex", path: "/usr/local/bin/codex", caps: null, fromLoginShell: true }, true);
    workspace.open.push(repo("/starter", "starter"), repo("/kid", "kid"), repo("/other", "other"));
    workspace.active = "/other";
    // Every project reads the same history here, so it is old enough to
    // leave the project the started session runs in under Inactive.
    const old = Math.floor(Date.now() / 1000) - 40 * 24 * 3600;
    fake.transcripts = [
      { id: "gone-1", title: "earlier work", modified: old, size: 400 },
      { id: "c1", title: "from a terminal", modified: old - 60, size: 400 },
    ];
    const gone = create("/starter");
    started(gone.key, "pty-0", "gone-1");
    closeStore(gone.key);
    const own = create("/other");
    started(own.key, "pty-1", "own-1");
    const starter = create("/starter");
    started(starter.key, "pty-2", "starter-1");
    const kid = create("/kid");
    started(kid.key, "pty-3", "kid-1");
    conductor.startedBy[kid.key] = starter.token;
    sessions.active = own.key;
    touch("/other", Date.now() - 1000);
    touch("/starter", Date.now() - 5000);
    touch("/kid", Date.now() - 30 * 24 * 3600 * 1000);

    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toHaveTextContent("Inactive 1 project"));
    await fireEvent.click(screen.getByTestId("started-session"));
    expect(workspace.active).toBe("/kid");
    await tick();

    const section = (path: string) =>
      document.querySelector<HTMLElement>(`[data-row="project:${path}"]`)!.closest("section")!;
    expect(section("/starter").querySelector("[data-testid='project-head']")).toHaveClass("on");
    expect(section("/other").querySelector("[data-testid='project-head']")).not.toHaveClass("on");
    await waitFor(() => expect(within(section("/starter")).getByTestId("earlier-fold")).toHaveTextContent("Earlier · 2"));
    expect(screen.queryAllByTestId("past-session")).toHaveLength(0);
    await fireEvent.click(within(section("/starter")).getByTestId("earlier-fold"));
    await waitFor(() => expect(within(section("/starter")).getByTestId("past-session")).toHaveTextContent("earlier work"));
    expect(screen.getAllByTestId("past-session")).toHaveLength(1);

    await fireEvent.click(within(section("/starter")).getByTestId("project-new-session"));
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/starter" }]);
    expect(palette.ready).toBe(true);
    pickItem(paletteItems().find((item) => item.kind === "change")!);
    const outcome = pickItem(paletteItems().find((item) => item.id === "agent:codex:terminal")!);
    if (outcome.type === "close") outcome.then();
    expect(sessions.all.at(-1)?.project).toBe("/starter");
    expect(sessions.all.at(-1)?.agent).toBe("codex");
  });

  // Cmd+1, Down, Enter, type: the pane is one tab stop with a cursor in it.
  it("walks the rows with the keyboard and confirms with Enter", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const first = create("/repo");
    started(first.key, "pty-1", "session-1");
    const second = create("/repo");
    started(second.key, "pty-2", "session-2");
    first.changedAt = second.changedAt - 1000;
    first.activeAt = first.changedAt;
    layout.focus = "sessions";

    render(SessionsPane);
    const nav = screen.getByTestId("sessions-nav");
    await waitFor(() => expect(document.activeElement).toBe(nav));

    // The cursor starts on the session you are in, the latest change on
    // top, and the first is under it.
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(sessions.active).toBe(first.key);
    expect(layout.focus).toBe("agent");
  });

  // Down goes through the rows in the order the pane shows them: the
  // sessions, then the fold of earlier ones.
  it("walks the rows in the order they are shown", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const only = create("/repo");
    started(only.key, "pty-1", "session-1");
    fake.transcripts = [
      { id: "abc-123", title: "from a terminal", modified: recent(), size: 400 },
    ];
    layout.focus = "sessions";

    render(SessionsPane);
    const nav = screen.getByTestId("sessions-nav");
    await waitFor(() =>
      expect(screen.getByTestId("earlier-fold")).toBeInTheDocument(),
    );

    expect(screen.getByTestId("session-row").closest("[data-row]")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getByTestId("earlier-fold")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(resume.open).toBe(true);
  });

  // A dialog takes the document's focus and leaves it on nothing when it
  // closes. The pane takes the keyboard back on the row the dialog opened
  // from, so the next arrow carries on from there and Enter still works.
  it("takes the keyboard back on the same row when a dialog closes", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.transcripts = [
      { id: "abc-123", title: "from a terminal", modified: recent(), size: 400 },
    ];
    layout.focus = "sessions";

    render(SessionsPane);
    const nav = screen.getByTestId("sessions-nav");
    await waitFor(() =>
      expect(screen.getByTestId("earlier-fold")).toBeInTheDocument(),
    );
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getByTestId("earlier-fold")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(resume.open).toBe(true);

    // The dialog had the keyboard; its going leaves the document on nothing.
    nav.blur();
    expect(document.activeElement).toBe(document.body);
    returnFocus();
    await waitFor(() => expect(document.activeElement).toBe(nav));
    expect(screen.getByTestId("earlier-fold")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "ArrowUp" });
    expect(screen.getByTestId("project-head")).toHaveClass("cursor");
  });

  // Coming in from another pane is different: the cursor starts over from
  // the session you are in, whatever a click left it on.
  it("starts the cursor over when entered from another pane", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const only = create("/repo");
    started(only.key, "pty-1", "session-1");
    layout.focus = "sessions";

    render(SessionsPane);
    const nav = screen.getByTestId("sessions-nav");
    await waitFor(() => expect(document.activeElement).toBe(nav));
    await fireEvent.keyDown(nav, { key: "ArrowUp" });
    expect(screen.getByTestId("project-head")).toHaveClass("cursor");

    focusPane("agent");
    nav.blur();
    await tick();
    focusPane("sessions");
    await waitFor(() => expect(document.activeElement).toBe(nav));
    expect(screen.getByTestId("session-row").closest("[data-row]")).toHaveClass(
      "cursor",
    );
  });

  // Nothing in the pane needs the mouse: the head and the Projects line
  // sit on the same cursor as the rows, the menus are walked with the
  // arrows, and Delete does what the × on a row does.
  it("reaches the title's tools, the head and the menus from the keyboard, and closes with Delete", async () => {
    workspace.open.push(repo("/repo", "repo"), repo("/other", "other"));
    workspace.active = "/repo";
    layout.focus = "sessions";
    fake.picked = 0;

    render(SessionsPane);
    const nav = screen.getByTestId("sessions-nav");
    // The cursor starts on the project you are in, not on the head.
    expect(screen.getByTestId("go-to")).not.toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Home" });
    expect(screen.getByTestId("project-sort")).toHaveClass("cursor");

    // The sort menu: Enter opens it, the arrows walk it and Enter picks,
    // which closes it.
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(screen.getByTestId("project-sort-menu")).toBeInTheDocument();
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(layout.projectSort).toBe("name");
    expect(screen.queryByTestId("project-sort-menu")).toBeNull();

    // The menu beside it holds the ways to open a project, and the
    // settings with their chord.
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getByTestId("sessions-menu")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(screen.getByTestId("open-project")).toHaveClass("at");
    expect(screen.getByTestId("menu-settings")).toHaveTextContent("Settings…");
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(fake.picked).toBe(1);
    expect(screen.queryByTestId("sessions-menu-items")).toBeNull();
    await fireEvent.keyDown(nav, { key: "Enter" });
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(remote.open).toBe(true);
    // A click does the same.
    await fireEvent.keyDown(nav, { key: "Enter" });
    await fireEvent.click(screen.getByTestId("open-project"));
    expect(fake.picked).toBe(2);

    // Then the field and the new-session button, then the projects.
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getByTestId("go-to")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getByTestId("new-session")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getAllByTestId("project-head")[0]).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Delete" });
    expect(workspace.open).toHaveLength(1);
  });

  // Closing a project is in its own menu, behind the ⋯ on its header or a
  // right click, never one slip from the + that starts a session.
  it("closes a project from its own menu, not from beside the +", async () => {
    workspace.open.push(repo("/repo", "repo"), repo("/other", "other"));
    workspace.active = "/repo";
    render(SessionsPane);
    const head = document.querySelector<HTMLElement>('[data-row="project:/repo"]')!;
    expect(within(head).queryByTestId("close-project")).toBeNull();
    await fireEvent.click(within(head).getByTestId("project-more"));
    const menu = within(head).getByTestId("project-menu");
    // Close, which stops everything running in the project, stands apart
    // below a separator, marked as what it is.
    const close = within(head).getByTestId("close-project");
    expect(close.previousElementSibling).toHaveAttribute("role", "separator");
    expect(close).toHaveClass("destructive");
    expect(menu.querySelectorAll('[role="separator"]')).toHaveLength(1);
    expect(within(head).getByTestId("project-menu-new")).not.toHaveClass("destructive");
    await fireEvent.click(close);
    expect(workspace.open.map((project) => project.path)).toEqual(["/other"]);

    // A right click opens it as well, and Escape closes it.
    const other = document.querySelector<HTMLElement>('[data-row="project:/other"] .project-row')!;
    await fireEvent.contextMenu(other);
    expect(screen.getByTestId("project-menu")).toBeInTheDocument();
    await fireEvent.keyDown(screen.getByTestId("sessions-nav"), { key: "Escape" });
    expect(screen.queryByTestId("project-menu")).toBeNull();
  });

  it("keeps an open menu's items in place, Move to Inactive disabled once something holds the project", async () => {
    workspace.open.push(repo("/repo", "repo"), repo("/other", "other"));
    workspace.active = "/repo";
    touch("/other");
    render(SessionsPane);
    const head = document.querySelector<HTMLElement>('[data-row="project:/other"]')!;
    const more = within(head).getByTestId("project-more");
    expect(more).toHaveAttribute("title", "New session, collapse, collapse all others, make inactive, close");
    await fireEvent.click(more);
    const item = within(head).getByTestId("project-menu-inactive");
    const items = () => within(head).getAllByRole("menuitem").map((one) => one.querySelector("span")!.textContent!.trim());
    const before = items();
    const pane = head.closest<HTMLElement>(".nav")!;
    for (let at = 0; at < before.indexOf("Move to Inactive"); at += 1) await fireEvent.keyDown(pane, { key: "ArrowDown" });

    const live = create("/other");
    started(live.key, "pty-1", "s-1");
    live.working = true;
    await waitFor(() => expect(item).toBeDisabled());
    expect(items()).toEqual(before);
    expect(item).toHaveClass("at");
    await fireEvent.keyDown(pane, { key: "Enter" });
    expect(workspace.open).toHaveLength(2);
    expect(projects.filed).toEqual({});
    expect(more).toHaveAttribute("title", "New session, collapse, collapse all others, make inactive, close");
    expect(within(head).getByTestId("project-menu-inactive-detail")).toHaveTextContent("A session is working");
  });

  it("offers Move to Inactive for a listed project, disabled with the reason while something holds it", async () => {
    workspace.open.push(repo("/repo", "repo"), repo("/old", "old"));
    workspace.active = "/repo";
    touch("/old", Date.now() - 30 * 24 * 3600 * 1000);
    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toBeInTheDocument());
    const head = document.querySelector<HTMLElement>('[data-row="project:/repo"]')!;
    await fireEvent.click(within(head).getByTestId("project-more"));
    const item = within(head).getByTestId("project-menu-inactive");
    expect(item).toHaveTextContent("Move to Inactive");
    expect(item).not.toHaveClass("destructive");
    expect(item.nextElementSibling).toHaveAttribute("role", "separator");

    const reasons = async (hold: (row: ReturnType<typeof create>) => void, words: string) => {
      const row = create("/repo");
      row.kind = "integrated";
      started(row.key, "pty-" + row.key, "s-" + row.key);
      hold(row);
      await fireEvent.click(within(head).getByTestId("project-more"));
      await fireEvent.click(within(head).getByTestId("project-more"));
      const held = within(head).getByTestId("project-menu-inactive");
      expect(held).toBeDisabled();
      expect(within(head).getByTestId("project-menu-inactive-detail")).toHaveTextContent(words);
      expect(held).toHaveAccessibleName("Move to Inactive");
      expect(held).toHaveAccessibleDescription(words);
      row.status = "exited";
      row.working = false;
      row.needs = null;
      row.unread = false;
    };
    await reasons((row) => (row.working = true), "A session is working");
    await reasons((row) => (row.needs = "permission"), "A session waits for your answer");
    await reasons((row) => (row.unread = true), "A session is unread");
    const two = [create("/repo"), create("/repo")];
    for (const row of two) {
      row.kind = "integrated";
      started(row.key, "pty-" + row.key, "s-" + row.key);
      row.working = true;
    }
    await fireEvent.click(within(head).getByTestId("project-more"));
    await fireEvent.click(within(head).getByTestId("project-more"));
    expect(within(head).getByTestId("project-menu-inactive-detail")).toHaveTextContent("2 sessions are working");
    for (const row of two) row.working = false;
    await fireEvent.click(within(head).getByTestId("project-more"));
    await fireEvent.click(within(head).getByTestId("project-more"));
    expect(within(head).getByTestId("project-menu-inactive")).toBeEnabled();
    expect(within(head).queryByTestId("project-menu-inactive-detail")).toBeNull();
    await fireEvent.click(screen.getByTestId("inactive-fold"));
    const idle = document.querySelector<HTMLElement>('[data-row="idle:/old"]')!;
    await fireEvent.click(within(idle).getByTestId("project-more"));
    expect(within(idle).getByTestId("close-project")).toBeInTheDocument();
    expect(within(idle).queryByTestId("project-menu-inactive")).toBeNull();
  });

  // Projects split by themselves: the one on screen, one with a live
  // session and one used within the span are in use; the rest fold under
  // Inactive at the foot, closed, each with when it was last used.
  it("folds the projects nobody has used lately under Inactive", async () => {
    const now = Date.now();
    workspace.open.push(
      repo("/here", "here"),
      repo("/live", "live"),
      repo("/lately", "lately"),
      repo("/old", "old"),
      repo("/older", "older"),
    );
    workspace.active = "/here";
    const live = create("/live");
    started(live.key, "pty-1", "session-1");
    sessions.active = live.key;
    touch("/here", now - 3600 * 1000);
    touch("/lately", now - 2 * 24 * 3600 * 1000);
    touch("/old", now - 9 * 24 * 3600 * 1000);
    touch("/older", now - 21 * 24 * 3600 * 1000);

    render(SessionsPane);
    const names = () =>
      [...document.querySelectorAll<HTMLElement>("[data-row^='project:'] .name")].map((name) => name.textContent);
    // Ordered by the user's own use: a project only an agent has been at
    // work in comes after the ones the user picked.
    expect(names()).toEqual(["here", "lately", "live"]);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toHaveTextContent("Inactive 2 projects"));
    expect(screen.queryByTestId("inactive-project")).toBeNull();

    await fireEvent.click(screen.getByTestId("inactive-fold"));
    const idle = screen.getAllByTestId("inactive-project");
    expect(idle.map((row) => row.querySelector(".name")!.textContent)).toEqual(["old", "older"]);
    expect(screen.getAllByTestId("inactive-when").map((when) => when.textContent)).toEqual(["1w", "3w"]);

    // Picking one brings it forward, and it is in use again.
    await fireEvent.click(idle[0]);
    expect(workspace.active).toBe("/old");
    expect(names()).toContain("old");
    expect(screen.getByTestId("inactive-fold")).toHaveTextContent("Inactive 1 project");

    // With the span at never, nothing folds.
    projects.inactiveAfter = "never";
    await tick();
    expect(screen.queryByTestId("inactive-fold")).toBeNull();
    expect(names()).toHaveLength(5);
  });

  // What the user is pointing at, or walking with the keyboard, stays
  // where it is: the order the user asked for settles once both leave.
  it("keeps the projects in their places whatever is picked or used, until the sort is picked again", async () => {
    workspace.open.push(repo("/a", "a"), repo("/b", "b"));
    workspace.active = "/a";
    touch("/a", Date.now() - 1000);
    touch("/b", Date.now() - 5000);
    render(SessionsPane);
    const names = () =>
      [...document.querySelectorAll<HTMLElement>("[data-row^='project:'] .name")].map((name) => name.textContent);
    expect(names()).toEqual(["a", "b"]);
    const pane = document.querySelector<HTMLElement>('[data-pane="sessions"]')!;

    await fireEvent.pointerEnter(pane);
    await fireEvent.click(screen.getByText("b"));
    expect(workspace.active).toBe("/b");
    expect(names()).toEqual(["a", "b"]);
    await fireEvent.pointerLeave(pane);
    expect(names()).toEqual(["a", "b"]);

    // A project opened now goes on top.
    workspace.open.push(repo("/c", "c"));
    touch("/c", Date.now() + 1000);
    await tick();
    expect(names()).toEqual(["c", "a", "b"]);

    // Picking the sort in use orders them, with the pointer in the pane too.
    await fireEvent.pointerEnter(pane);
    await fireEvent.click(screen.getByTestId("project-sort"));
    await fireEvent.click(screen.getByTestId("project-sort-used"));
    expect(names()).toEqual(["c", "b", "a"]);
  });

  // A click leaves the keyboard in the pane, but it is the pointer that
  // is there: the order settles as the pointer leaves. Walking the rows
  // with the keyboard holds it again.
  it("keeps a project under Inactive while the pointer that picked it is in the pane, then puts it last of the active ones", async () => {
    workspace.open.push(repo("/a", "a"), repo("/b", "b"), repo("/c", "c"));
    workspace.active = "/a";
    touch("/a", Date.now() - 5000);
    touch("/b", Date.now() - 1000);
    touch("/c", Date.now() - 60 * 24 * 3600 * 1000);
    render(SessionsPane);
    const names = () =>
      [...document.querySelectorAll<HTMLElement>("[data-row^='project:'] .name")].map((name) => name.textContent);
    const pane = document.querySelector<HTMLElement>('[data-pane="sessions"]')!;
    expect(names()).toEqual(["b", "a"]);
    await fireEvent.click(await screen.findByTestId("inactive-fold"));

    await fireEvent.pointerEnter(pane);
    await fireEvent.click(screen.getByTestId("inactive-project"), { detail: 1 });
    expect(workspace.active).toBe("/c");
    await tick();
    expect(names()).toEqual(["b", "a"]);
    expect(document.querySelector('[data-row="idle:/c"]')).toHaveClass("marked");
    await fireEvent.pointerLeave(pane);
    await waitFor(() => expect(names()).toEqual(["b", "a", "c"]));
    expect(document.querySelector('[data-row="project:/c"]')).toHaveClass("marked");
  });

  // An agent at work moves no project: only the user's own use does.
  it("leaves the projects where they are while an agent works", async () => {
    workspace.open.push(repo("/a", "a"), repo("/b", "b"));
    workspace.active = "/a";
    touch("/a", Date.now() - 1000);
    touch("/b", Date.now() - 5000);
    const busy = create("/b");
    started(busy.key, "pty-1", "session-1");
    render(SessionsPane);
    const names = () =>
      [...document.querySelectorAll<HTMLElement>("[data-row^='project:'] .name")].map((name) => name.textContent);
    expect(names()).toEqual(["a", "b"]);
    busy.working = true;
    busy.changedAt = Date.now() + 1000;
    busy.activeAt = busy.changedAt;
    await tick();
    expect(names()).toEqual(["a", "b"]);
  });

  // Picked under Inactive, a project comes forward among the active ones,
  // and the pane goes to where it landed with the cursor on its header.
  it("scrolls to an inactive project picked, where it lands", async () => {
    workspace.open.push(repo("/here", "here"), repo("/old", "old"));
    workspace.active = "/here";
    touch("/here");
    touch("/old", Date.now() - 30 * 24 * 3600 * 1000);
    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toBeInTheDocument());
    await fireEvent.click(screen.getByTestId("inactive-fold"));
    const scrolled = vi.mocked(Element.prototype.scrollIntoView);
    scrolled.mockClear();
    await fireEvent.click(screen.getByTestId("inactive-project"));
    const head = document.querySelector<HTMLElement>('[data-row="project:/old"]')!;
    await waitFor(() => expect(scrolled.mock.contexts).toContain(head.closest("section")));
    expect(head).toHaveClass("cursor");
  });

  // The clock that keeps histories fresh passes over inactive projects,
  // so one that comes back is read again on the way out.
  it("reads an inactive project's history again when it leaves Inactive", async () => {
    workspace.open.push(repo("/here", "here"), repo("/old", "old"));
    workspace.active = "/here";
    touch("/here");
    touch("/old", Date.now() - 30 * 24 * 3600 * 1000);
    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toBeInTheDocument());
    fake.read = [];
    await fireEvent.click(screen.getByTestId("inactive-fold"));
    await fireEvent.click(screen.getByTestId("inactive-project"));
    await waitFor(() => expect(fake.read.flat()).toContain("/old"));
    expect(fake.read.flat()).not.toContain("/here");
  });

  it("starts a session in an inactive project from its own button", async () => {
    workspace.open.push(repo("/here", "here"), repo("/old", "old"));
    workspace.active = "/here";

    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toBeInTheDocument());
    await fireEvent.click(screen.getByTestId("inactive-fold"));
    const idle = document.querySelector<HTMLElement>('[data-row="idle:/old"]')!;
    await fireEvent.click(within(idle).getByTestId("project-more"));
    await fireEvent.click(within(idle).getByTestId("project-menu-new"));
    // The menu asks in the palette, and nothing starts until it answers.
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/old" }]);
    expect(palette.ready).toBe(true);
    expect(sessions.all).toHaveLength(0);
    startReady();
    expect(workspace.active).toBe("/old");
    expect(sessions.all.map((session) => session.project)).toEqual(["/old"]);
    // The project left behind was on screen, so it stays where it is.
    await waitFor(() => expect(screen.queryByTestId("inactive")).toBeNull());
    expect([...document.querySelectorAll("[data-row^='project:'] .name")].map((name) => name.textContent)).toEqual(["here", "old"]);
  });

  // A row left from the last quit starts once it is on screen, so asking
  // for a new session in its project puts none of the project's own there:
  // the session on screen stays until the new one starts.
  describe("asking for a new session in a project not on screen", () => {
    function twoProjects() {
      applyDetect({ id: "codex", path: "/usr/local/bin/codex", caps: null, fromLoginShell: true }, true);
      workspace.open.push(repo("/here", "here"), repo("/there", "there"));
      workspace.active = "/here";
      const here = create("/here", null, "claude-code");
      started(here.key, "pty-1", "session-1");
      const left = reopened("/there", "t-1", "claude-code", null, null, null);
      sessions.active = here.key;
      return { here, left };
    }

    const heads = () =>
      [...document.querySelectorAll<HTMLElement>("[data-row^='project:'] .name")].map((name) => name.textContent);

    it("asks in the palette from the header's + and changes nothing else until it is answered", async () => {
      const { here, left } = twoProjects();
      touch("/here");
      const asked = Date.now() - 3600 * 1000;
      touch("/there", asked);
      render(SessionsPane);
      await waitFor(() => expect(heads()).toEqual(["here", "there"]));
      const head = document.querySelector<HTMLElement>('[data-row="project:/there"]')!;
      await fireEvent.click(within(head).getByTestId("project-new-session"));

      expect(palette.open).toBe(true);
      expect(palette.mode).toBe("new");
      expect(palette.steps).toEqual([{ kind: "project", path: "/there" }]);
      expect(palette.ready).toBe(true);
      expect(workspace.active).toBe("/here");
      expect(sessions.active).toBe(here.key);
      expect(left.status).toBe("dormant");
      // Asking is not using the project yet: it keeps its place, after the
      // pointer has left the pane as well.
      expect(projects.used["/there"]).toBe(asked);
      await fireEvent.pointerLeave(document.querySelector<HTMLElement>('[data-pane="sessions"]')!);
      expect(heads()).toEqual(["here", "there"]);

      pickItem(paletteItems().find((item) => item.kind === "change")!);
      const outcome = pickItem(paletteItems().find((item) => item.id === "agent:codex:terminal")!);
      if (outcome.type === "close") outcome.then();
      const made = sessions.all.at(-1)!;
      expect(made.project).toBe("/there");
      expect(made.agent).toBe("codex");
      expect(workspace.active).toBe("/there");
      expect(sessions.active).toBe(made.key);
      expect(left.status).toBe("dormant");
      expect(projects.used["/there"]).toBeGreaterThan(asked);
    });

    it("asks in the palette from an inactive project's menu, leaving it under Inactive until it is answered", async () => {
      const { here, left } = twoProjects();
      touch("/here");
      const asked = Date.now() - 30 * 24 * 3600 * 1000;
      touch("/there", asked);
      render(SessionsPane);
      await waitFor(() => expect(screen.getByTestId("inactive-fold")).toBeInTheDocument());
      await fireEvent.click(screen.getByTestId("inactive-fold"));
      const idle = document.querySelector<HTMLElement>('[data-row="idle:/there"]')!;
      await fireEvent.click(within(idle).getByTestId("project-more"));
      await fireEvent.click(within(idle).getByTestId("project-menu-new"));

      expect(palette.open).toBe(true);
      expect(palette.mode).toBe("new");
      expect(palette.steps).toEqual([{ kind: "project", path: "/there" }]);
      expect(palette.ready).toBe(true);
      expect(workspace.active).toBe("/here");
      expect(sessions.active).toBe(here.key);
      expect(left.status).toBe("dormant");
      expect(projects.used["/there"]).toBe(asked);
      expect(heads()).toEqual(["here"]);
      expect(screen.getByTestId("inactive-project")).toHaveTextContent("there");

      // Answering starts the session in it, which brings it among the
      // active projects.
      startReady();
      const made = sessions.all.at(-1)!;
      expect(made.project).toBe("/there");
      expect(workspace.active).toBe("/there");
      expect(sessions.active).toBe(made.key);
      expect(left.status).toBe("dormant");
      expect(projects.used["/there"]).toBeGreaterThan(asked);
      await waitFor(() => expect(heads()).toContain("there"));
    });
  });

  it("orders the projects by last used or by name, from the sort menu", async () => {
    const now = Date.now();
    workspace.open.push(repo("/b", "beta"), repo("/a", "alpha"), repo("/c", "gamma"));
    workspace.active = "/c";
    touch("/b", now - 1000);
    touch("/a", now - 5000);
    touch("/c", now - 9000);
    const names = () =>
      [...document.querySelectorAll<HTMLElement>("[data-row^='project:'] .name")].map((name) => name.textContent);

    render(SessionsPane);
    expect(screen.getByTestId("project-sort")).toHaveAttribute("aria-label", "Sort projects: Last used");
    expect(names()).toEqual(["beta", "alpha", "gamma"]);

    await fireEvent.click(screen.getByTestId("project-sort"));
    expect(screen.getByTestId("project-sort-used")).toHaveAttribute("aria-checked", "true");
    await fireEvent.click(screen.getByTestId("project-sort-name"));
    expect(screen.queryByTestId("project-sort-menu")).toBeNull();
    expect(screen.getByTestId("project-sort")).toHaveAttribute("aria-label", "Sort projects: Name");
    expect(names()).toEqual(["alpha", "beta", "gamma"]);
  });

  // The fold and what it lets out are on the cursor path like any row,
  // and Delete on an inactive project closes it.
  it("walks the Inactive fold with the keyboard", async () => {
    workspace.open.push(repo("/here", "here"), repo("/old", "old"));
    workspace.active = "/here";
    layout.focus = "sessions";

    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("inactive-fold")).toBeInTheDocument());
    const nav = screen.getByTestId("sessions-nav");
    await waitFor(() => expect(document.activeElement).toBe(nav));
    const at = () => nav.querySelector(".cursor")?.getAttribute("data-row");

    await fireEvent.keyDown(nav, { key: "End" });
    expect(at()).toBe("inactive");
    await fireEvent.keyDown(nav, { key: "Enter" });
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(at()).toBe("idle:/old");
    await fireEvent.keyDown(nav, { key: "Delete" });
    expect(workspace.open.map((project) => project.path)).toEqual(["/here"]);
    expect(screen.queryByTestId("inactive-fold")).toBeNull();
  });

  // A live row: the name and when it last changed, then the line the
  // agent left and the model. A row left from the last quit: one line
  // with its time, and nothing else.
  it("draws a live session on two lines and a row left from the last quit on one", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const live = create("/repo", null, "claude-code", null, null, "claude-opus-4-1");
    started(live.key, "pty-1", "session-1");
    live.note = "Tests green, ready to merge.";
    const left = reopened("/repo", "t-1", "claude-code", null, "sonnet", null);
    fake.transcripts = [{ id: "t-1", title: "yesterday's work", modified: Math.floor(Date.now() / 1000) - 3 * 86_400, size: 1 }];

    render(SessionsPane);
    const row = (key: string) =>
      document.querySelector<HTMLElement>(`[data-row="session:${key}"] [data-testid="session-row"]`)!;
    await waitFor(() => expect(row(left.key).querySelector(".when")!.textContent).not.toBe("now"));
    expect(row(live.key).querySelector(".label")).toHaveTextContent("New session");
    expect(row(live.key).querySelector(".when")).toHaveTextContent("now");
    expect(within(row(live.key)).getByTestId("session-note")).toHaveTextContent("Tests green, ready to merge.");
    expect(within(row(live.key)).getByTestId("session-model")).toHaveTextContent("Opus 4.1");
    expect(row(live.key)).toHaveClass("two");

    expect(row(left.key)).not.toHaveClass("two");
    expect(row(left.key).querySelector(".dot")).toHaveClass("dormant");
    expect(row(left.key).querySelector(".when")!.textContent).toMatch(/^(Sun|Mon|Tue|Wed|Thu|Fri|Sat)$/);
    expect(within(row(left.key)).queryByTestId("session-model")).toBeNull();
    expect(screen.queryByTestId("agent-tag")).toBeNull();

    // A session asking for a permission says so in the accent.
    live.needs = "permission";
    await tick();
    expect(within(row(live.key)).getByTestId("session-note")).toHaveClass("asking");
  });

  // A session that started others says what they are doing on its
  // second line. Folded, that line says it once in words, with a dot for
  // each beside it, and the chevron at its end lets them out again.
  it("folds the sessions a session started into words and dots, behind a chevron", async () => {
    workspace.open.push(repo("/repo", "repo"), repo("/other", "other"));
    workspace.active = "/repo";
    const starter = create("/repo", null, "claude-code", null, null, "claude-opus-4-1");
    started(starter.key, "pty-1", "starter-1");
    const here = create("/repo", null, "claude-code", null, null, "sonnet");
    started(here.key, "pty-2", "kid-1");
    const there = create("/other", null, "claude-code", null, null, "sonnet");
    started(there.key, "pty-3", "kid-2");
    const done = create("/repo", null, "claude-code", null, null, "sonnet");
    started(done.key, "pty-4", "kid-3");
    for (const kid of [here, there, done]) conductor.startedBy[kid.key] = starter.token;
    there.needs = "permission";
    done.status = "exited";

    render(SessionsPane);
    const row = () => document.querySelector<HTMLElement>(`[data-row="session:${starter.key}"]`)!;
    const kids = screen.getAllByTestId("started-session");
    expect(kids).toHaveLength(3);
    // Its own name first, then the project it runs in, which gives way first.
    const elsewhere = kids.find((kid) => kid.querySelector(".where") !== null)!;
    expect(elsewhere.querySelector(".label")!.nextElementSibling).toHaveClass("where");
    expect(elsewhere.querySelector(".where")).toHaveTextContent("other");
    expect(within(row()).getByTestId("orchestrator-summary")).toHaveTextContent("1 running, 1 asking, 1 done");
    expect(within(row()).getByTestId("session-model")).toHaveTextContent("Opus 4.1");
    // A session whose turn is over is done though its process still runs,
    // unless work it left in the background goes on.
    here.turnEnd = "done";
    await tick();
    expect(within(row()).getByTestId("orchestrator-summary")).toHaveTextContent(/^1 asking, 2 done$/);
    here.background = ["npm test"];
    await tick();
    expect(within(row()).getByTestId("orchestrator-summary")).toHaveTextContent(/^1 running, 1 asking, 1 done$/);
    here.background = [];
    // Nor while a session of its own works, whether it has been read or not.
    const own = create("/repo", null, "claude-code", null, null, "sonnet");
    started(own.key, "pty-5", "kid-4");
    conductor.startedBy[own.key] = here.token;
    own.working = true;
    for (const unread of [false, true]) {
      here.unread = unread;
      await tick();
      expect(within(row()).getByTestId("orchestrator-summary")).toHaveTextContent(/^1 running, 1 asking, 1 done$/);
    }
    own.working = false;
    await tick();
    expect(within(row()).getByTestId("orchestrator-summary")).toHaveTextContent(/^1 asking, 2 done$/);
    closeStore(own.key);
    here.unread = false;
    here.turnEnd = null;
    await tick();

    const chevron = within(row()).getByTestId("collapse-started");
    expect(chevron).toHaveAttribute("aria-expanded", "true");
    await fireEvent.click(chevron);
    expect(screen.queryAllByTestId("started-session")).toHaveLength(0);
    expect(within(row()).getByTestId("orchestrator-summary")).toHaveTextContent("1 running, 1 asking, 1 done");
    const dots = within(row()).getByTestId("started-dots");
    expect(dots.querySelectorAll(".dot")).toHaveLength(3);
    expect(dots).toHaveTextContent(/^$/);
    expect(within(row()).queryByTestId("session-model")).toBeNull();
    expect(within(row()).getByTestId("collapse-started")).toHaveAttribute("aria-expanded", "false");
  });

  // More than a few rows with nothing running fold their tail into one row
  // that counts them, on the cursor path like the rest. Open, it stays
  // where it was with the rows it holds under it, and closes them again.
  it("folds the tail of the quiet rows into one row that counts them", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const day = 86_400;
    const at = Math.floor(Date.now() / 1000);
    fake.transcripts = [1, 2, 3, 4, 5].map((n) => ({ id: `t-${n}`, title: `work ${n}`, modified: at - n * day, size: 1 }));
    for (const n of [1, 2, 3, 4, 5]) reopened("/repo", `t-${n}`, "claude-code", null, null, null);
    layout.focus = "sessions";

    render(SessionsPane);
    // Each row's time is its transcript's, once the history is read.
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 3"));
    const labels = () => screen.getAllByTestId("session-row").map((row) => row.querySelector(".label")!.textContent);
    await waitFor(() => expect(labels().every((label) => /^work \d$/.test(label!))).toBe(true));
    expect(labels()).toHaveLength(2);

    const shown = labels();

    const nav = screen.getByTestId("sessions-nav");
    await waitFor(() => expect(document.activeElement).toBe(nav));
    await fireEvent.keyDown(nav, { key: "Home" });
    for (let i = 0; i < 7; i += 1) await fireEvent.keyDown(nav, { key: "ArrowDown" });
    const fold = screen.getByTestId("earlier-fold");
    expect(fold).toHaveClass("cursor");
    expect(fold).toHaveAttribute("aria-expanded", "false");
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(screen.getByTestId("earlier-fold")).toBe(fold);
    expect(fold).toHaveAttribute("aria-expanded", "true");
    expect(fold).toHaveTextContent("Earlier · 3");
    // The rows it let out stand under it, the ones shown before above it,
    // and the cursor walks on from it to the first of them.
    const rows = [...document.querySelectorAll("[data-row^='session:'], [data-row^='more:']")];
    expect(rows.map((row) => row.getAttribute("data-row")!.split(":")[0])).toEqual([
      "session",
      "session",
      "more",
      "session",
      "session",
      "session",
    ]);
    expect(labels().slice(0, 2)).toEqual(shown);
    expect(new Set(labels())).toEqual(new Set(["work 1", "work 2", "work 3", "work 4", "work 5"]));
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(rows[3]).toHaveClass("cursor");

    await fireEvent.keyDown(nav, { key: "ArrowUp" });
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(fold).toHaveAttribute("aria-expanded", "false");
    expect(labels()).toEqual(shown);
  });

  it("opens a dormant child from its past starter without creating another row", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.transcripts = ["lead", "child"].map(id => ({
      id, title: id, modified: Math.floor(Date.now() / 1000), size: 1,
    }));
    sessions.mine["/repo"] = ["lead", "child"];
    sessions.tokens.lead = { project: "/repo", token: "lead-token" };
    const child = reopened("/repo", "child", "claude-code", null, null, null);
    conductor.startedBy[child.key] = "lead-token";
    child.unread = false;
    render(SessionsPane);
    await fireEvent.click(await screen.findByTestId("earlier-fold"));
    await fireEvent.click(await screen.findByTestId("finished-fold"));
    await fireEvent.click(screen.getByTestId("finished-session"));
    expect(sessions.active).toBe(child.key);
    expect(sessions.all).toHaveLength(1);
  });

  // A past session is over, so it stands after every row left open at
  // the last quit, however lately it changed, and the fold takes it
  // before any of those.
  it("puts the past sessions among the older rows left open, latest first", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const hour = 3600;
    const at = Math.floor(Date.now() / 1000);
    const transcript = (id: string, hours: number) => ({ id, title: id, modified: at - hours * hour, size: 1 });
    fake.transcripts = [
      transcript("left-1", 1),
      transcript("past-1", 2),
      transcript("left-2", 3),
      transcript("past-2", 4),
      transcript("left-3", 5),
      transcript("left-4", 3.5),
    ];
    for (const id of ["left-1", "left-2", "left-3", "left-4"]) reopened("/repo", id, "claude-code", null, null, null);
    localStorage.setItem("chord.mine", JSON.stringify({ "/repo": ["left-1", "left-2", "left-3", "left-4", "past-1", "past-2"] }));
    loadRemembered();

    render(SessionsPane);
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 4"));
    await fireEvent.click(screen.getByTestId("earlier-fold"));
    const names = [...document.querySelectorAll("[data-row]")]
      .filter((row) => /^(session|past|more):/.test(row.getAttribute("data-row")!))
      .map((row) => row.querySelector(".label, .fold-text")!.textContent);
    expect(names).toEqual(["left-1", "left-2", "Earlier · 4", "past-1", "left-4", "past-2", "left-3"]);
  });

  // A live row's × moves it into Earlier and stops nothing. It stays there
  // with its run going until it is active again or opened, and Delete on
  // the row does the same.
  it("moves a live session into Earlier without stopping it", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const one = create("/repo", null, "claude-code");
    started(one.key, "pty-1", "session-1");
    const two = create("/repo", null, "claude-code");
    started(two.key, "pty-2", "session-2");
    layout.focus = "sessions";

    render(SessionsPane);
    const row = () => document.querySelector(`[data-row="session:${one.key}"]`);
    const x = within(row() as HTMLElement).getByTestId("close-session");
    expect(x).toHaveAttribute("title", "Move to Earlier");
    expect(x.getAttribute("aria-label")).toMatch(/^Move .* to Earlier$/);
    await fireEvent.click(x);
    await fireEvent.focusOut(screen.getByTestId("sessions-nav"));
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1"));
    expect(row()).toBeNull();
    expect(sessions.all.map((session) => session.key)).toContain(one.key);
    expect(byKey(one.key)!.ptyId).toBe("pty-1");

    // Opened from Earlier, it stays there.
    await fireEvent.click(screen.getByTestId("earlier-fold"));
    const tucked = row() as HTMLElement;
    expect(within(tucked).queryByTestId("close-session")).toBeNull();
    await fireEvent.click(within(tucked).getByTestId("session-row"));
    expect(sessions.active).toBe(one.key);
    await tick();
    expect(row()).toHaveClass("on");
    expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1");
    await fireEvent.focusOut(screen.getByTestId("sessions-nav"));

    // Active again after the move, it comes back by itself.
    byKey(one.key)!.activeAt = Date.now() - 2000;
    moveToEarlier(one, Date.now() - 1000);
    byKey(one.key)!.activeAt = Date.now();
    await waitFor(() => expect(screen.queryByTestId("earlier-fold")).toBeNull());

    // Delete on the row moves it as the × does.
    const nav = screen.getByTestId("sessions-nav");
    const at = () => nav.querySelector(".cursor")?.getAttribute("data-row");
    for (let step = 0; step < 10 && at() !== `session:${one.key}`; step += 1)
      await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(at()).toBe(`session:${one.key}`);
    await fireEvent.keyDown(nav, { key: "Delete" });
    await fireEvent.focusOut(nav);
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1"));
    expect(sessions.all.map((session) => session.key)).toContain(one.key);
  });

  it.each([
    ["failed", "child"], ["failed", "starter"],
    ["crashed", "child"], ["crashed", "starter"],
  ] as const)("lets × move a read %s session's %s row into Earlier", async (status, target) => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const starter = create("/repo");
    started(starter.key, "pty-1", "lead");
    const kid = create("/repo");
    started(kid.key, "pty-2", "child");
    conductor.startedBy[kid.key] = target === "child" ? "gone" : starter.token;
    kid.status = status;
    kid.unread = false;
    render(SessionsPane);
    const key = target === "child" ? kid.key : starter.key;
    const row = () => document.querySelector<HTMLElement>(`[data-row="session:${key}"]`);
    await fireEvent.click(within(row()!).getByTestId("close-session"));
    await tick();
    expect(row()).toBeNull();
    expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1");
  });

  it("lets an old starter fold once its crashed child has been read", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const starter = create("/repo");
    started(starter.key, "pty-1", "lead");
    starter.status = "dormant";
    starter.activeAt = Date.now() - 20 * 24 * 3600 * 1000;
    const kid = create("/repo");
    started(kid.key, "pty-2", "child");
    conductor.startedBy[kid.key] = starter.token;
    kid.status = "crashed";
    kid.unread = true;
    sessions.active = null;
    render(SessionsPane);
    expect(screen.getByTestId("started-session")).toBeInTheDocument();
    kid.unread = false;
    await tick();
    expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1");
  });

  // A moved row that needs the user stands out of Earlier while it does,
  // and goes back once that is over unless it was active since the move.
  it("keeps a moved row visible while it needs attention or a child asks, not while one runs", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const one = create("/repo", null, "claude-code");
    started(one.key, "pty-1", "session-1");
    const two = create("/repo", null, "claude-code");
    started(two.key, "pty-2", "session-2");
    byKey(one.key)!.activeAt = Date.now() - 2000;
    moveToEarlier(one, Date.now() - 1000);

    render(SessionsPane);
    const fold = () => screen.queryByTestId("earlier-fold");
    await waitFor(() => expect(fold()).toHaveTextContent("Earlier · 1"));

    byKey(one.key)!.needs = "permission";
    await waitFor(() => expect(fold()).toBeNull());
    expect(document.querySelector(`[data-row="session:${one.key}"]`)).not.toBeNull();
    byKey(one.key)!.needs = null;
    await waitFor(() => expect(fold()).toHaveTextContent("Earlier · 1"));

    byKey(one.key)!.unread = true;
    await waitFor(() => expect(fold()).toBeNull());
    byKey(one.key)!.unread = false;
    await waitFor(() => expect(fold()).toHaveTextContent("Earlier · 1"));

    // A child at work goes along with its starter; one that asks holds it out.
    const kid = create("/repo", null, "claude-code");
    conductor.startedBy[kid.key] = one.token;
    started(kid.key, "pty-3", "session-3");
    sessions.active = two.key;
    byKey(kid.key)!.working = true;
    await tick();
    expect(fold()).toHaveTextContent("Earlier · 1");
    byKey(kid.key)!.needs = "permission";
    await waitFor(() => expect(fold()).toBeNull());
    byKey(kid.key)!.needs = null;
    await waitFor(() => expect(fold()).toHaveTextContent("Earlier · 1"));

    // Answered, and so active since the move, it stays in its own place.
    byKey(one.key)!.needs = "permission";
    await waitFor(() => expect(fold()).toBeNull());
    byKey(one.key)!.needs = null;
    byKey(one.key)!.activeAt = Date.now();
    await tick();
    expect(fold()).toBeNull();
  });

  /** Opens one project with a session of its own running, and the pane. */
  function leaving() {
    fake.killed = [];
    fake.kill = async (id) => {
      fake.killed.push(id);
    };
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const mine = create("/repo", null, "claude-code");
    started(mine.key, "pty-1", "session-1");
    byKey(mine.key)!.activeAt = Date.now() - 2000;
    layout.focus = "agent";
    render(SessionsPane);
    const row = (key: string) => document.querySelector<HTMLElement>(`[data-row="session:${key}"]`);
    const x = (key: string) => within(row(key)!).queryByTestId("close-session");
    const child = (turnEnd: "completed" | null = "completed") => {
      const kid = create("/repo", null, "claude-code");
      conductor.startedBy[kid.key] = mine.token;
      started(kid.key, `pty-${kid.key}`, `session-${kid.key}`);
      sessions.active = mine.key;
      Object.assign(byKey(kid.key)!, { activeAt: Date.now() - 2000, turnEnd, working: turnEnd === null });
      return byKey(kid.key)!;
    };
    return { mine: byKey(mine.key)!, row, x, child };
  }

  it("puts a working session away with ×, unread or not, and stops nothing", async () => {
    const { mine, x } = leaving();
    mine.working = true;
    mine.unread = true;
    await tick();
    expect(x(mine.key)).toHaveAttribute("title", "Move to Earlier");
    await fireEvent.click(x(mine.key)!);
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1"));
    expect(mine).toMatchObject({ unread: false, working: true, status: "running", ptyId: "pty-1" });
    expect(fake.killed).toEqual([]);
  });

  it("gives no × to a session that asks, nor to the starter of one, and Delete leaves both", async () => {
    const { mine, x, row, child } = leaving();
    mine.needs = "permission";
    await tick();
    expect(x(mine.key)).toBeNull();
    mine.needs = null;
    const kid = child();
    kid.needs = "permission";
    await tick();
    expect(x(mine.key)).toBeNull();
    expect(x(kid.key)).toBeNull();
    await fireEvent.keyDown(screen.getByTestId("sessions-nav"), { key: "Delete" });
    await tick();
    expect(row(mine.key)).not.toBeNull();
    expect(screen.queryByTestId("earlier-fold")).toBeNull();
  });

  it("puts a finished started session in Done under its starter, and gives one at work no ×", async () => {
    const { x, row, child } = leaving();
    const kid = child(null);
    await waitFor(() => expect(row(kid.key)).not.toBeNull());
    expect(x(kid.key)).toBeNull();
    Object.assign(kid, { working: false, turnEnd: "completed", unread: true });
    await waitFor(() => expect(x(kid.key)).toHaveAttribute("title", "Move to Done"));
    await fireEvent.click(x(kid.key)!);
    await waitFor(() => expect(screen.getByTestId("finished-fold")).toHaveTextContent("Done · 1"));
    expect(kid).toMatchObject({ status: "running", unread: false });
    expect(fake.killed).toEqual([]);
    // What it says next brings it back under its starter.
    kid.unread = true;
    await waitFor(() => expect(row(kid.key)).not.toBeNull());
    expect(screen.queryByTestId("finished-fold")).toBeNull();
  });

  it("puts a starter away with the sessions it started that are at work", async () => {
    const { mine, x, child } = leaving();
    child(null);
    await tick();
    await fireEvent.click(x(mine.key)!);
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1"));
    expect(fake.killed).toEqual([]);
  });

  it("stops a session from its menu, which leaves it among the past ones with no ×", async () => {
    fake.transcripts = [{ id: "session-1", title: "first", modified: recent(), size: 400 }];
    const { mine, row } = leaving();
    await fireEvent.contextMenu(within(row(mine.key)!).getByTestId("session-row"));
    expect(screen.getByTestId("session-menu-stop")).toHaveTextContent("Stop session");
    await fireEvent.click(screen.getByTestId("session-menu-stop"));
    await waitFor(() => expect(sessions.all).toHaveLength(0));
    expect(fake.killed).toEqual(["pty-1"]);
    await fireEvent.focusOut(screen.getByTestId("sessions-nav"));
    await fireEvent.click(await screen.findByTestId("earlier-fold"));
    const past = await screen.findByTestId("past-session");
    expect(within(past.closest<HTMLElement>(".session")!).queryByRole("button", { name: /Archive|Move to/ })).toBeNull();
    const nav = screen.getByTestId("sessions-nav");
    for (let step = 0; step < 12 && !nav.querySelector(".cursor")?.getAttribute("data-row")?.startsWith("past:"); step += 1)
      await fireEvent.keyDown(nav, { key: "ArrowDown" });
    await fireEvent.keyDown(nav, { key: "Delete" });
    await tick();
    expect(screen.getByTestId("past-session")).toBeInTheDocument();
  });

  it("keeps the row and says so when a stop fails, and closes it when the run had gone", async () => {
    const { mine, row } = leaving();
    const stop = async () => {
      await fireEvent.contextMenu(within(row(mine.key)!).getByTestId("session-row"));
      await fireEvent.click(screen.getByTestId("session-menu-stop"));
    };
    fake.kill = async () => {
      throw "could not stop the agent: denied";
    };
    await stop();
    await waitFor(() => expect(screen.getByTestId("reopen-error")).toHaveTextContent("did not stop. It goes on as it was."));
    expect(mine).toMatchObject({ status: "running", ptyId: "pty-1" });
    expect(row(mine.key)).not.toBeNull();
    fake.kill = async () => {
      throw "no such session";
    };
    await stop();
    await waitFor(() => expect(sessions.all).toHaveLength(0));
    expect(screen.queryByTestId("reopen-error")).toBeNull();
  });

  /** The pane with the pointer in it, which keeps the lines up. */
  async function leavingHere() {
    const made = leaving();
    const pane = document.querySelector<HTMLElement>('[data-pane="sessions"]')!;
    await fireEvent.pointerEnter(pane);
    const line = () => screen.queryByTestId("left-line");
    const nav = screen.getByTestId("sessions-nav");
    return { ...made, pane, line, nav };
  }

  it("leaves a line where the row stood, whose Undo brings the unread row back just as it was", async () => {
    const { mine, x, row, line, nav } = await leavingHere();
    Object.assign(mine, { unread: true, note: "All done", notice: "All done", changedAt: 1234 });
    await tick();
    await fireEvent.click(x(mine.key)!);
    await waitFor(() => expect(line()).toHaveTextContent("Moved to Earlier"));
    expect(screen.queryByTestId("earlier-fold")).toBeNull();
    expect(x(mine.key)).toBeNull();
    expect(mine).toMatchObject({ unread: false, note: null });
    await fireEvent.click(screen.getByTestId("left-line-back"));
    await waitFor(() => expect(line()).toBeNull());
    expect(mine).toMatchObject({ unread: true, note: "All done", notice: "All done", changedAt: 1234, status: "running" });
    expect(row(mine.key)).toHaveTextContent("All done");
    // The second click of a double click does not open the row it lands on.
    const before = sessions.active;
    sessions.active = null;
    await fireEvent.click(within(row(mine.key)!).getByTestId("session-row"), { detail: 2 });
    expect(sessions.active).toBeNull();
    sessions.active = before;
    expect(nav).toBeInTheDocument();
  });

  it("closes the line once the pointer leaves, and shows the row at once when its session asks", async () => {
    const { mine, x, row, line, pane } = await leavingHere();
    await fireEvent.click(x(mine.key)!);
    await waitFor(() => expect(line()).not.toBeNull());
    mine.needs = "permission";
    await waitFor(() => expect(within(row(mine.key)!).queryByTestId("session-row")).not.toBeNull());
    expect(line()).toBeNull();
    mine.needs = null;
    await waitFor(() => expect(line()).not.toBeNull());
    await fireEvent.pointerLeave(pane);
    await waitFor(() => expect(line()).toBeNull());
    expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1");
  });

  it("lets a row taken out of Earlier leave it at once, with the pointer in the pane", async () => {
    const { mine, x, line, pane } = await leavingHere();
    await fireEvent.click(x(mine.key)!);
    await waitFor(() => expect(line()).not.toBeNull());
    await fireEvent.pointerLeave(pane);
    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1"));
    await fireEvent.pointerEnter(pane);
    // As another window's Undo does.
    takeFromEarlier(mine);
    await waitFor(() => expect(screen.queryByTestId("earlier-fold")).toBeNull());
  });

  it("closes the line on typing to an agent, not on a key held alone", async () => {
    const { mine, x, line } = await leavingHere();
    const agent = document.createElement("section");
    agent.dataset.pane = "agent";
    document.body.append(agent);
    await fireEvent.click(x(mine.key)!);
    await waitFor(() => expect(line()).not.toBeNull());
    await fireEvent.keyDown(agent, { key: "Shift" });
    expect(line()).not.toBeNull();
    await fireEvent.keyDown(agent, { key: "a" });
    await waitFor(() => expect(line()).toBeNull());
    agent.remove();
  });

  it("walks from line to line with Delete, and takes one back with Enter", async () => {
    const { mine, line, nav, row } = await leavingHere();
    const two = create("/repo", null, "claude-code");
    started(two.key, "pty-2", "session-2");
    byKey(two.key)!.activeAt = Date.now() - 5000;
    sessions.active = mine.key;
    await waitFor(() => expect(row(two.key)).not.toBeNull());
    await fireEvent.keyDown(nav, { key: "Delete" });
    await waitFor(() => expect(row(mine.key)).toHaveTextContent("Moved to Earlier"));
    // Held down, the key does nothing more.
    await fireEvent.keyDown(nav, { key: "Delete", repeat: true });
    expect(row(mine.key)).toHaveClass("cursor");
    // On the line it steps on, and only the next press puts that one away.
    await fireEvent.keyDown(nav, { key: "Delete" });
    await waitFor(() => expect(row(two.key)).toHaveClass("cursor"));
    expect(row(two.key)).not.toHaveTextContent("Moved to Earlier");
    await fireEvent.keyDown(nav, { key: "Delete" });
    await waitFor(() => expect(row(two.key)).toHaveTextContent("Moved to Earlier"));
    await fireEvent.keyDown(nav, { key: "Delete" });
    expect(row(two.key)).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Enter" });
    await waitFor(() => expect(row(two.key)).not.toHaveTextContent("Moved to Earlier"));
    expect(line()).toHaveTextContent("Moved to Earlier");
  });

  it("takes a started session back from Done to its place on the rail", async () => {
    const { x, row, child, line } = await leavingHere();
    const one = child();
    const two = child();
    await waitFor(() => expect(row(two.key)).not.toBeNull());
    await fireEvent.click(x(one.key)!);
    await waitFor(() => expect(line()).toHaveTextContent("Moved to Done"));
    expect(screen.queryByTestId("finished-fold")).toBeNull();
    const order = () => [...document.querySelectorAll<HTMLElement>(".session.kid")].map((each) => each.dataset.row);
    expect(order()).toEqual([`session:${one.key}`, `session:${two.key}`]);
    await fireEvent.click(screen.getByTestId("left-line-back"));
    await waitFor(() => expect(line()).toBeNull());
    expect(order()).toEqual([`session:${one.key}`, `session:${two.key}`]);
    expect(within(row(one.key)!).getByTestId("started-session")).toBeInTheDocument();
  });

  it("resumes a stopped session from its line, off screen as it was", async () => {
    const { mine, row, child, line } = await leavingHere();
    const one = child();
    const two = child(null);
    const token = one.token;
    one.turns = 1;
    await waitFor(() => expect(row(two.key)).not.toBeNull());
    fake.transcripts = [{ id: one.id!, title: "first", modified: recent(), size: 400 }];
    await fireEvent.contextMenu(within(row(one.key)!).getByTestId("started-session"));
    await fireEvent.click(screen.getByTestId("session-menu-stop"));
    await waitFor(() => expect(line()).toHaveTextContent("Stopped"));
    expect(byKey(one.key)).toBeNull();
    expect(screen.queryByTestId("finished-fold")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: /^Resume/ }));
    await waitFor(() => expect(line()).toBeNull());
    const again = sessions.all.find((each) => each.id === one.id || each.resumedFrom === one.id)!;
    expect(again).toMatchObject({ token, status: "starting" });
    expect(sessions.active).toBe(mine.key);
  });

  it("starts a new session from the keyboard", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    layout.focus = "sessions";

    render(SessionsPane);
    const nav = screen.getByTestId("sessions-nav");
    // The head's button, after the title's tools and the field.
    await fireEvent.keyDown(nav, { key: "Home" });
    for (let step = 0; step < 3; step += 1) await fireEvent.keyDown(nav, { key: "ArrowDown" });
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/repo" }]);
    expect(sessions.all).toHaveLength(0);
    startReady();
    expect(sessions.all).toHaveLength(1);
    expect(layout.focus).toBe("agent");
  });

  // The whole point of the model: looking at another session kills nothing.
  it("switches session on click without stopping the other", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    const first = create("/repo");
    started(first.key, "pty-1", "session-1");
    const second = create("/repo");
    started(second.key, "pty-2", "session-2");

    render(SessionsPane);
    await fireEvent.click(
      document.querySelector<HTMLElement>(`[data-row="session:${first.key}"] [data-testid="session-row"]`)!,
    );

    expect(sessions.active).toBe(first.key);
    expect(second.status).toBe("running");
  });

  // Phase 3: what Claude Code has already done here, read off disk.
  it("lists past sessions of its own behind Earlier", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.transcripts = [
      {
        id: "abc-123",
        title: "rename the token cache",
        modified: recent(),
        size: 400,
      },
    ];
    localStorage.setItem(
      "chord.mine",
      JSON.stringify({ "/repo": ["abc-123"] }),
    );
    loadRemembered();

    render(SessionsPane);
    await fireEvent.click(await screen.findByTestId("earlier-fold"));
    await waitFor(() =>
      expect(screen.getByText("rename the token cache")).toBeInTheDocument(),
    );
    expect(screen.queryByTestId("earlier-sessions")).not.toBeInTheDocument();
  });

  // Transcripts from Claude Code run in a plain terminal share the directory.
  // They are there to resume, behind a fold, not mixed in with our own.
  it("folds away sessions that came from outside the app", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.transcripts = [
      { id: "abc-123", title: "from a terminal", modified: recent(), size: 400 },
      { id: "def-456", title: "another terminal", modified: recent(100), size: 400 },
    ];

    render(SessionsPane);
    await waitFor(() =>
      expect(screen.getByTestId("earlier-fold")).toBeInTheDocument(),
    );
    // With nothing folded in place, the fold counts them and opens a dialog.
    expect(screen.getByTestId("earlier-fold").textContent!.trim()).toBe("Earlier · 2");
    expect(screen.getByTestId("earlier-fold")).not.toHaveAttribute("aria-expanded");
    expect(screen.queryByTestId("earlier-sessions")).toBeNull();
    expect(screen.queryByTestId("past-session")).not.toBeInTheDocument();

    await fireEvent.click(screen.getByTestId("earlier-fold"));
    expect(resume.open).toBe(true);
    expect(offered().map((entry) => entry.id)).toEqual(["abc-123", "def-456"]);
  });

  it("opens a past session as a live one, resumed by id", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.transcripts = [
      { id: "abc-123", title: "earlier work", modified: recent(), size: 400 },
    ];

    render(SessionsPane);
    await waitFor(() =>
      expect(screen.getByTestId("earlier-fold")).toBeInTheDocument(),
    );
    await fireEvent.click(screen.getByTestId("earlier-fold"));
    pickResume(offered()[0]);

    expect(sessions.all).toHaveLength(1);
    expect(sessions.all[0].resumedFrom).toBe("abc-123");
  });

  it("keeps a past session behind Earlier once it is open", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.transcripts = [
      { id: "abc-123", title: "earlier work", modified: recent(), size: 400 },
    ];

    render(SessionsPane);
    await waitFor(() =>
      expect(screen.getByTestId("earlier-fold")).toBeInTheDocument(),
    );
    await fireEvent.click(screen.getByTestId("earlier-fold"));
    pickResume(offered()[0]);

    await waitFor(() => expect(screen.getByTestId("earlier-fold")).toHaveAttribute("aria-expanded", "false"));
    await fireEvent.click(screen.getByTestId("earlier-fold"));
    expect(screen.getByTestId("session-row")).toBeInTheDocument();
    expect(screen.queryByTestId("past-session")).toBeNull();
    expect(screen.getByTestId("earlier-fold")).toHaveTextContent("Earlier · 1");
  });

  it("adds another session on request", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";

    render(SessionsPane);
    await fireEvent.click(screen.getByTestId("new-session"));
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/repo" }]);
    expect(sessions.all).toHaveLength(0);
    startReady();
    expect(sessions.all).toHaveLength(1);
  });

  it("offers no new session while there is no agent to run", () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    resetHarnesses();
    applyDetect(
      { id: "claude-code", path: null, caps: null, fromLoginShell: true },
      true,
    );
    applyDetect(
      { id: "codex", path: null, caps: null, fromLoginShell: true },
      true,
    );

    render(SessionsPane);
    expect(screen.getByTestId("new-session")).toBeDisabled();
  });

  // One new-session button in the head, which asks in the palette with the
  // project on screen filled in, and one in each project's header, which
  // asks for a session in that project.
  it("offers a new session from the head and from each project's header", async () => {
    workspace.open.push(repo("/one", "one"), repo("/two", "two"));
    workspace.active = "/one";
    touch("/two");

    render(SessionsPane);
    expect(screen.getAllByTestId("new-session")).toHaveLength(1);
    await fireEvent.click(screen.getByTestId("new-session"));
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/one" }]);
    expect(sessions.all).toHaveLength(0);
    resetPalette();

    const heads = screen.getAllByTestId("project-new-session");
    expect(heads).toHaveLength(2);
    await fireEvent.click(
      document.querySelector<HTMLElement>('[data-row="project:/two"] [data-testid="project-new-session"]')!,
    );
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: "/two" }]);
    expect(sessions.all).toHaveLength(0);
    startReady();
    expect(workspace.active).toBe("/two");
    expect(sessions.all.map((session) => session.project)).toEqual(["/two"]);

    // With no project on screen the head's asks which.
    resetPalette();
    workspace.active = null;
    await tick();
    await fireEvent.click(screen.getByTestId("new-session"));
    expect(palette.steps).toEqual([]);
  });

  // A session asked for from a project's + starts through the palette's own
  // call, on its defaults or on the agent changed to.
  it("starts a session the way the palette does", async () => {
    workspace.open.push(repo("/one", "one"), repo("/two", "two"));
    workspace.active = "/one";
    touch("/one");
    touch("/two");

    render(SessionsPane);
    const plus = (path: string) =>
      document.querySelector<HTMLElement>(`[data-row="project:${path}"] [data-testid="project-new-session"]`)!;
    await fireEvent.click(plus("/two"));
    expect(startSession).not.toHaveBeenCalled();
    startReady();
    expect(startSession).toHaveBeenCalledTimes(1);
    expect(startSession).toHaveBeenLastCalledWith("/two", undefined, undefined, undefined, undefined, null);
    expect(Date.now() - projects.used["/two"]).toBeLessThan(1000);

    applyDetect({ id: "codex", path: "/usr/local/bin/codex", caps: null, fromLoginShell: true }, true);
    await tick();
    resetPalette();
    await fireEvent.click(plus("/one"));
    expect(startSession).toHaveBeenCalledTimes(1);
    pickItem(paletteItems().find((item) => item.kind === "change")!);
    const outcome = pickItem(paletteItems().find((item) => item.id === "agent:codex:terminal")!);
    expect(startSession).toHaveBeenCalledTimes(1);
    if (outcome.type === "close") outcome.then();
    expect(startSession).toHaveBeenCalledTimes(2);
    expect(startSession).toHaveBeenLastCalledWith("/one", "codex", undefined, undefined, "terminal", null);
    expect(sessions.all.map((session) => [session.project, session.agent])).toEqual([
      ["/two", "claude-code"],
      ["/one", "codex"],
    ]);
  });

  // Two projects of one name each show the part of the path that tells
  // them apart, dimmed in front of the name.
  it("dims the path that tells two projects of one name apart", () => {
    workspace.open.push(repo("/work/app", "app"), repo("/spike/app", "app"));
    workspace.active = "/work/app";
    touch("/spike/app", Date.now() - 1000);
    touch("/work/app");

    render(SessionsPane);
    const names = screen.getAllByTestId("project-head").map((head) => head.querySelector(".name")!);
    expect(names.map((name) => name.textContent)).toEqual(["work/app", "spike/app"]);
    expect(names.map((name) => name.querySelector(".prefix")?.textContent)).toEqual(["work/", "spike/"]);
  });

  // The field at the top opens go to and shows its chord, by a click and
  // from the keyboard. With no accounts there is nothing for a foot to say:
  // the settings are in the menu, and under their chord.
  it("opens go to from the field and the settings from the menu, with no foot", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    layout.focus = "sessions";

    render(SessionsPane);
    expect(screen.getByTestId("go-to")).toHaveTextContent("Go to a session or project");
    expect(screen.getByTestId("go-to").querySelector("kbd")).toHaveTextContent(describeChord(chordFor("goto")));
    expect(describeChord(chordFor("goto"))).not.toBe(describeChord(chordFor("palette")));
    await fireEvent.click(screen.getByTestId("go-to"));
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("goto");
    resetPalette();
    const nav = screen.getByTestId("sessions-nav");
    await fireEvent.keyDown(nav, { key: "Home" });
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    await fireEvent.keyDown(nav, { key: "ArrowDown" });
    expect(screen.getByTestId("go-to")).toHaveClass("cursor");
    await fireEvent.keyDown(nav, { key: "Enter" });
    expect(palette.open).toBe(true);
    expect(palette.mode).toBe("goto");
    expect(document.querySelector(".foot")).toBeNull();
    expect(screen.queryByTestId("pane-settings")).toBeNull();
    await fireEvent.click(screen.getByTestId("sessions-menu"));
    await fireEvent.click(screen.getByTestId("menu-settings"));
    expect(settings.open).toBe(true);
  });

  // The sort and the menu sit on the pane's title row; the head under it
  // is the field and the new-session button, and nothing more.
  it("puts the sort and the menu on the title's row", () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    render(SessionsPane);
    const header = document.querySelector<HTMLElement>('[data-pane="sessions"] > header')!;
    expect(within(header).getByTestId("project-sort")).toBeInTheDocument();
    expect(within(header).getByTestId("sessions-menu")).toBeInTheDocument();
    expect(document.querySelector(".sortbar")).toBeNull();
    expect(screen.queryByText("Projects", { exact: true })).toBeNull();
  });
});

// Off macOS the window is undecorated and the app draws the controls at the
// end of the rightmost header. jsdom reports no platform, which is not a Mac.
describe("the window controls", () => {
  it("sit at the end of the rightmost pane's header and drive the window", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.controls = [];
    render(ChangesPane);
    const controls = screen.getByTestId("window-controls");
    await fireEvent.click(
      within(controls).getByRole("button", { name: "Minimize" }),
    );
    await fireEvent.click(
      within(controls).getByRole("button", { name: "Maximize" }),
    );
    await fireEvent.click(
      within(controls).getByRole("button", { name: "Close" }),
    );
    expect(fake.controls).toEqual(["minimize", "maximize", "close"]);
  });

  it("are not on a pane that is not at the right edge", () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    render(SessionsPane);
    expect(screen.queryByTestId("window-controls")).not.toBeInTheDocument();
  });

  it("have a menu button at the start of the sessions pane's header that asks for the native menu", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.controls = [];
    render(SessionsPane);
    await fireEvent.click(screen.getByTestId("app-menu"));
    expect(fake.controls).toEqual(["menu"]);
  });

  // Shift+Tab from the rows reaches the menu button before them. The pane
  // leaves the keyboard there, and still takes it to the rows when it is
  // asked for from another pane.
  it("keep the keyboard on the menu button when Tab puts it there", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    layout.focus = "agent";
    render(SessionsPane);
    const menu = screen.getByTestId("app-menu");
    menu.focus();
    await tick();
    expect(layout.focus).toBe("sessions");
    expect(document.activeElement).toBe(menu);

    focusPane("agent");
    menu.blur();
    await tick();
    focusPane("sessions");
    await waitFor(() => expect(document.activeElement).toBe(screen.getByTestId("sessions-nav")));
  });
});

describe("the changes toolbar", () => {
  beforeEach(async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    fake.status = [
      { path: "src/cache/mod.rs", status: "M", add: 1, del: 1, binary: false },
      { path: "src/lib.rs", status: "M", add: 1, del: 1, binary: false },
    ];
    fake.fileList = ["Cargo.toml", "src/cache/mod.rs", "src/lib.rs"];
  });

  it("narrows the tree as you type", async () => {
    render(ChangesPane);
    await waitFor(() =>
      expect(screen.getAllByRole("treeitem").length).toBeGreaterThan(0),
    );
    await fireEvent.input(screen.getByTestId("search-field"), {
      target: { value: "cache" },
    });
    const names = screen
      .getAllByRole("treeitem")
      .map((row) => row.textContent?.trim());
    expect(names.some((name) => name?.includes("mod.rs"))).toBe(true);
    expect(names.some((name) => name?.includes("lib.rs"))).toBe(false);
  });

  it("says there are no changes once they are read, and not before", async () => {
    fake.status = [];
    files.readFrom = null;
    render(ChangesPane);
    expect(screen.queryByTestId("changes-none")).not.toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId("changes-none")).toBeInTheDocument());
    fake.status = [{ path: "src/lib.rs", status: "M", add: 1, del: 1, binary: false }];
    await refresh();
    await waitFor(() => expect(screen.queryByTestId("changes-none")).not.toBeInTheDocument());
  });

  it("puts scope and view in the menu, with their chords", async () => {
    render(ChangesPane);
    await fireEvent.click(screen.getByTestId("changes-menu"));
    expect(screen.getByTestId("menu-scope-changed")).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByTestId("menu-scope-all")).toHaveTextContent(
      /⌘⇧A|Ctrl\+Shift\+A/,
    );
    await fireEvent.click(screen.getByTestId("menu-scope-all"));
    expect(files.scope).toBe("all");
    // Choosing closes the menu.
    expect(screen.queryByTestId("changes-menu-items")).not.toBeInTheDocument();
  });

  it("names the scope's key once in the menu, on what it goes to", async () => {
    files.scope = "changed";
    render(ChangesPane);
    await waitFor(() => expect(screen.getAllByRole("treeitem").length).toBeGreaterThan(0));
    await fireEvent.click(screen.getByTestId("changes-menu"));
    const named = () =>
      [...screen.getByTestId("changes-menu-items").querySelectorAll("kbd")].map((key) =>
        key.closest("button")?.getAttribute("data-testid"),
      );
    expect(named()).toEqual(["menu-scope-all"]);
    files.scope = "all";
    await waitFor(() => expect(named()).toEqual(["menu-scope-changed"]));
  });

  // Lines mode: the hits stand in for the tree, and one opens the file there.
  it("lists hits in lines mode and opens a file at the line", async () => {
    render(ChangesPane);
    await waitFor(() =>
      expect(screen.getAllByRole("treeitem").length).toBeGreaterThan(0),
    );
    await fireEvent.click(screen.getByTestId("mode-lines"));
    await fireEvent.input(screen.getByTestId("search-field"), {
      target: { value: "needle" },
    });
    await fireEvent.keyDown(screen.getByTestId("search-field"), {
      key: "Enter",
    });
    await waitFor(() =>
      expect(screen.getByTestId("search-hit")).toBeInTheDocument(),
    );
    expect(screen.getByTestId("search-file")).toHaveTextContent("src/lib.rs");
    expect(screen.getByTestId("search-hit")).toHaveTextContent("4");
    expect(
      screen.getByTestId("search-hit").querySelector("mark"),
    ).toHaveTextContent("needle");

    await fireEvent.click(screen.getByTestId("search-hit"));
    expect(files.selected).toBe("src/lib.rs");
    expect(files.target).toEqual({ path: "src/lib.rs", line: 4, view: "content" });
    expect(layout.mode).toBe("reviewing");
  });

  it("clears the field on Escape before leaving it", async () => {
    render(ChangesPane);
    const field = screen.getByTestId("search-field");
    await fireEvent.input(field, { target: { value: "lib" } });
    await fireEvent.keyDown(field, { key: "Escape" });
    expect(files.query).toBe("");
  });
});

/** The scope is in the pane's menu: open it, pick, it closes. */
async function chooseAll() {
  await fireEvent.click(screen.getByTestId("changes-menu"));
  await fireEvent.click(screen.getByTestId("menu-scope-all"));
  // The listing is read in the background; the rows follow once it lands.
  await treeSettled();
  await waitFor(() => expect(files.everythingLoaded).toBe(true));
}

async function chooseContent() {
  await fireEvent.click(screen.getByTestId("view-content"));
}

describe("the file tree", () => {
  beforeEach(async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    await refresh();
  });

  it("nests changed files under their folders", async () => {
    await renderChanges();
    expect(rowNames()).toEqual([
      "src",
      "cache",
      "mod.rs",
      "lib.rs",
      "token_cache.rs",
    ]);
  });

  it("marks folders as folders and files as selectable", async () => {
    await renderChanges();
    const rows = screen.getAllByRole("treeitem");
    expect(rows[0]).toHaveAttribute("aria-expanded", "true");
    expect(rows[2]).not.toHaveAttribute("aria-expanded");
  });

  it("indents by depth", async () => {
    await renderChanges();
    const rows = screen.getAllByRole("treeitem");
    expect(rows[0]).toHaveAttribute("aria-level", "1");
    expect(rows[1]).toHaveAttribute("aria-level", "2");
    expect(rows[2]).toHaveAttribute("aria-level", "3");
  });

  it("shows the status letter and line counts on a file row", async () => {
    await renderChanges();
    const row = screen.getByText("mod.rs").closest("[role='treeitem']")!;
    expect(within(row as HTMLElement).getByText("M")).toBeInTheDocument();
    expect(within(row as HTMLElement).getByText("+18")).toBeInTheDocument();
  });

  // The reason the tree is usable with hundreds of files: only the folders
  // holding the agent's work are open.
  it("opens folders with changes and leaves the rest shut", async () => {
    await renderChanges();
    await chooseAll();

    expect(rowNames()).toContain("cache");
    expect(rowNames()).toContain("store.rs");
    expect(rowNames()).toContain("docs");
    expect(rowNames()).not.toContain("architecture.md");
    expect(rowNames()).not.toContain("watcher.rs");
  });

  it("opens a folder when it is clicked, and shuts it again", async () => {
    await renderChanges();
    await chooseAll();

    await fireEvent.click(screen.getByText("docs"));
    expect(rowNames()).toContain("architecture.md");

    await fireEvent.click(screen.getByText("docs"));
    expect(rowNames()).not.toContain("architecture.md");
  });

  it("folds a chain of folders that hold nothing else into one row", async () => {
    await renderChanges();
    await chooseAll();
    // docs holds only one file, so it never folds; src/git holds only one too.
    await fireEvent.click(screen.getByText("git"));
    expect(rowNames()).toContain("watcher.rs");
  });

  it("opens a file into the viewer", async () => {
    await renderChanges();
    await fireEvent.click(screen.getByText("lib.rs"));
    expect(layout.mode).toBe("reviewing");
    expect(files.selected).toBe("src/lib.rs");
    expect(screen.getByTestId("viewer")).toBeInTheDocument();
  });

  it("stays on screen beside the viewer once a file is open", async () => {
    await renderChanges();
    await fireEvent.click(screen.getByText("lib.rs"));
    expect(tree()).toBeInTheDocument();
    expect(rowNames()).toEqual([
      "src",
      "cache",
      "mod.rs",
      "lib.rs",
      "token_cache.rs",
    ]);
  });

  it("switches files without leaving the viewer", async () => {
    await renderChanges();
    await fireEvent.click(screen.getByText("lib.rs"));
    await fireEvent.click(screen.getByText("token_cache.rs"));
    expect(files.selected).toBe("src/token_cache.rs");
    expect(layout.mode).toBe("reviewing");
  });
});

describe("tree keyboard navigation", () => {
  beforeEach(async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    await refresh();
  });

  const cursorName = () => {
    const id = tree().getAttribute("aria-activedescendant")!;
    return document
      .getElementById(id)!
      .querySelector(".name")!
      .textContent!.trim();
  };

  it("starts on the first row", async () => {
    await renderChanges();
    expect(cursorName()).toBe("src");
  });

  it("moves down and up", async () => {
    await renderChanges();
    await fireEvent.keyDown(tree(), { key: "ArrowDown" });
    expect(cursorName()).toBe("cache");
    await fireEvent.keyDown(tree(), { key: "ArrowUp" });
    expect(cursorName()).toBe("src");
  });

  // The column runs on past the last file into the sections' headers, and
  // stops there rather than wrapping.
  it("stops at the ends rather than wrapping", async () => {
    await renderChanges();
    await fireEvent.keyDown(tree(), { key: "ArrowUp" });
    expect(cursorName()).toBe("src");
    await fireEvent.keyDown(tree(), { key: "End" });
    expect(tree().getAttribute("aria-activedescendant")).toBe("browser-fold");
    await fireEvent.keyDown(tree(), { key: "ArrowDown" });
    expect(tree().getAttribute("aria-activedescendant")).toBe("browser-fold");
    await fireEvent.keyDown(tree(), { key: "ArrowUp" });
    expect(tree().getAttribute("aria-activedescendant")).toBe("processes-fold");
    await fireEvent.keyDown(tree(), { key: "ArrowUp" });
    expect(cursorName()).toBe("token_cache.rs");
  });

  it("shuts a folder with left and opens it with right", async () => {
    await renderChanges();
    await fireEvent.keyDown(tree(), { key: "ArrowLeft" });
    expect(rowNames()).toEqual(["src"]);
    await fireEvent.keyDown(tree(), { key: "ArrowRight" });
    expect(rowNames()).toContain("cache");
  });

  it("steps into an open folder with right", async () => {
    await renderChanges();
    await fireEvent.keyDown(tree(), { key: "ArrowRight" });
    expect(cursorName()).toBe("cache");
  });

  it("climbs to the parent with left from a file", async () => {
    await renderChanges();
    await fireEvent.keyDown(tree(), { key: "End" });
    await fireEvent.keyDown(tree(), { key: "ArrowUp" });
    await fireEvent.keyDown(tree(), { key: "ArrowUp" });
    expect(cursorName()).toBe("token_cache.rs");
    await fireEvent.keyDown(tree(), { key: "ArrowLeft" });
    expect(cursorName()).toBe("src");
  });

  it("opens the file under the cursor with Enter", async () => {
    await renderChanges();
    await fireEvent.keyDown(tree(), { key: "Home" });
    await fireEvent.keyDown(tree(), { key: "ArrowDown" });
    await fireEvent.keyDown(tree(), { key: "ArrowDown" });
    expect(cursorName()).toBe("mod.rs");

    await fireEvent.keyDown(tree(), { key: "Enter" });
    expect(files.selected).toBe("src/cache/mod.rs");
    expect(layout.mode).toBe("reviewing");
  });

  it("leaves keys it does not use to the pane", async () => {
    await renderChanges();
    await fireEvent.keyDown(tree(), { key: "a" });
    expect(cursorName()).toBe("src");
  });
});

describe("ChangesPane without git", () => {
  // The pane is entirely git-based, so it says so rather than reporting
  // "not a git repository" as an error on every refresh.
  it("says a folder is not a repository rather than failing to read it", async () => {
    workspace.open.push(repo("/tmp/notes", "notes", false));
    workspace.active = "/tmp/notes";

    render(ChangesPane);
    expect(await screen.findByTestId("not-git")).toBeInTheDocument();
    expect(screen.queryByTestId("changes-error")).not.toBeInTheDocument();
  });

  it("shows nothing of the sort for a repository", async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    await renderChanges();
    expect(screen.queryByTestId("not-git")).not.toBeInTheDocument();
    expect(screen.queryByTestId("folder-notice")).not.toBeInTheDocument();
  });

  // The orchestrator folder is no open project, so the pane has nothing
  // of it to watch, and says why rather than an empty tree alone.
  it("says the orchestrator folder is no project to show changes for", async () => {
    const folder = "/home/ada/.chord/orchestrator";
    resetFolder(folder);
    try {
      workspace.active = folder;
      render(ChangesPane);
      expect(await screen.findByTestId("folder-notice")).toHaveTextContent(
        "This folder holds sessions to resume. It is not a project, so there are no changes to show.",
      );
      expect(screen.queryByTestId("not-git")).not.toBeInTheDocument();
    } finally {
      resetFolder();
    }
  });
});

describe("ChangesPane head", () => {
  beforeEach(async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    await refresh();
  });

  it("carries the field and the menu in one head", async () => {
    await renderChanges();
    expect(screen.getByTestId("search-field")).toBeInTheDocument();
    expect(
      screen.getByRole("radiogroup", { name: /what to search/i }),
    ).toBeInTheDocument();
    expect(screen.getByTestId("changes-menu")).toBeInTheDocument();
  });

  it("has the ways a file is shown in the viewer and not in the menu", async () => {
    await renderChanges();
    expect(screen.queryByTestId("viewer-views")).not.toBeInTheDocument();
    await fireEvent.click(screen.getByText("mod.rs"));
    expect(screen.getByTestId("view-diff")).toHaveAttribute("aria-checked", "true");
    expect(screen.getByTestId("view-content")).toHaveAttribute("aria-checked", "false");
    expect(screen.queryByTestId("view-rendered")).not.toBeInTheDocument();
    await fireEvent.click(screen.getByTestId("changes-menu"));
    expect(screen.queryAllByRole("menuitemradio", { name: /diff|whole file|rendered/i })).toEqual([]);
  });

  // The connection between the two controls: no changes means no diff.
  it("disables Diff for a file that has no changes", async () => {
    await renderChanges();
    await chooseAll();
    await fireEvent.click(screen.getByText("Cargo.toml"));
    expect(screen.getByTestId("view-diff")).toBeDisabled();
    expect(screen.getByTestId("view-diff")).toHaveAttribute("title", "No uncommitted changes");
    expect(screen.getByTestId("view-content")).toHaveAttribute(
      "aria-checked",
      "true",
    );
  });

  it("closes back to the tree alone", async () => {
    await renderChanges();
    await fireEvent.click(screen.getByText("lib.rs"));
    await fireEvent.click(
      screen.getByRole("button", { name: /close the viewer/i }),
    );
    expect(layout.mode).toBe("working");
    expect(screen.queryByTestId("viewer")).not.toBeInTheDocument();
    expect(tree()).toBeInTheDocument();
  });
});

describe("FileViewer", () => {
  beforeEach(async () => {
    workspace.open.push(repo("/repo", "repo"));
    workspace.active = "/repo";
    await refresh();
  });

  it("shows the diff by default", async () => {
    await renderChanges();
    await fireEvent.click(screen.getByText("mod.rs"));

    const viewer = screen.getByTestId("viewer");
    expect(viewer).toHaveAttribute("data-view", "diff");
    expect(within(viewer).getByText("@@ -1,9 +1,12 @@")).toBeInTheDocument();
  });

  it("switches to the whole file", async () => {
    await renderChanges();
    await fireEvent.click(screen.getByText("mod.rs"));
    await chooseContent();

    const viewer = screen.getByTestId("viewer");
    expect(viewer).toHaveAttribute("data-view", "content");
    expect(
      within(viewer).queryByText("@@ -1,9 +1,12 @@"),
    ).not.toBeInTheDocument();
  });

  it("falls back to content for a file with no diff", async () => {
    await renderChanges();
    await chooseAll();
    await fireEvent.click(screen.getByText("Cargo.toml"));
    expect(screen.getByTestId("viewer")).toHaveAttribute(
      "data-view",
      "content",
    );
  });

  it("shows a deleted file by its diff, with the whole file dimmed", async () => {
    await renderChanges();
    await fireEvent.click(screen.getByText("token_cache.rs"));
    expect(screen.getByTestId("viewer")).toHaveAttribute("data-view", "diff");
    expect(screen.getByTestId("view-content")).toBeDisabled();
    expect(screen.getByTestId("view-content")).toHaveAttribute("title", "Deleted");
  });
});
