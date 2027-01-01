import { flushSync } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  close,
  followOpenRequests,
  openPath,
  projectLabel,
  removeLeftover,
  reset,
  restore,
  retryProjects,
  startSession,
  untouched,
  workspace,
} from "$lib/workspace.svelte";
import { loadUsed, projects, resetProjects } from "$lib/projects.svelte";
import {
  reopened,
  reset as resetSessions,
  select,
  sessions,
} from "$lib/sessions.svelte";

/** Folders waiting to be taken, and the window's word that more are. */
const fake = vi.hoisted(() => {
  const state = {
    away: false,
    waiting: [] as string[],
    told: null as (() => void) | null,
    /** How long each path takes to be described, and how many are being. */
    delays: {} as Record<string, number>,
    describing: 0,
    mostAtOnce: 0,
    tabsClosed: [] as unknown[],
  };
  const core = {
    projectInfo: async (path: string) => {
      if (path.endsWith("/gone")) throw { kind: "projectInfo", message: "gone" };
      if (path.startsWith("chord://") && state.away) throw new Error("arbitrary transport failure");
      state.describing += 1;
      state.mostAtOnce = Math.max(state.mostAtOnce, state.describing);
      await new Promise((resolve) => setTimeout(resolve, state.delays[path] ?? 0));
      state.describing -= 1;
      return {
        path,
        name: path.split("/").pop()!,
        repository: path,
        isGit: true,
      };
    },
    setWindowTitle: async () => {},
    browserCloseOwner: async (owner: unknown) => {
      state.tabsClosed.push(owner);
      return { tabs: [], owner: null, active: null };
    },
    takeOpened: async () => state.waiting.splice(0),
    onOpenRequested: async (handler: () => void) => {
      state.told = handler;
      return () => (state.told = null);
    },
  };
  return { state, core };
});

vi.mock("$lib/core", () => ({ core: () => fake.core }));

const repo = (path: string) => ({
  path,
  name: path.split(/[\\/]/).pop()!,
  repository: path,
  isGit: true,
});

/** What is stored for the next start. */
function stored(): { open: string[]; active: string | null } {
  return JSON.parse(localStorage.getItem("chord.workspace") ?? "null");
}

beforeEach(() => {
  reset();
  fake.state.away = false;
  resetSessions();
  fake.state.waiting = [];
  fake.state.tabsClosed = [];
  fake.state.told = null;
  fake.state.delays = {};
  fake.state.describing = 0;
  fake.state.mostAtOnce = 0;
  localStorage.clear();
  resetProjects();
});

describe("restoring the open projects", () => {
  it("keeps an unavailable machine through saves and restarts, then opens in place", async () => {
    const remote = "chord://lab/project";
    fake.state.away = true;
    localStorage.setItem("chord.workspace", JSON.stringify({ open: [remote, "/local"], active: remote }));
    await restore();
    await vi.waitFor(() => expect(workspace.offline).toEqual([remote]));
    await openPath("/chosen");
    expect(stored().open).toEqual([remote, "/local", "/chosen"]);
    reset();
    const arriving = await restore();
    await vi.waitFor(() => expect(workspace.offline).toEqual([remote]));
    await openPath("/another");
    expect(stored().open).toEqual([remote, "/local", "/chosen", "/another"]);
    fake.state.away = false;
    retryProjects("chord://lab");
    await Promise.all(arriving.values());
    expect(workspace.open.map((project) => project.path)).toEqual([remote, "/local", "/chosen", "/another"]);
    expect(workspace.active).toBe("/another");
    expect(workspace.offline).toEqual([]);
  });

  it("keeps the saved front without showing it after its machine was away", async () => {
    fake.state.away = true;
    const remote = "chord://lab/project";
    localStorage.setItem("chord.workspace", JSON.stringify({ open: [remote, "/local"], active: remote }));
    const arriving = await restore();
    await vi.waitFor(() => expect(workspace.offline).toEqual([remote]));
    fake.state.away = false;
    retryProjects("chord://lab");
    await Promise.all(arriving.values());
    expect(workspace.active).toBe("/local");
    expect(stored().active).toBe(remote);
    expect(untouched()).toBe(false);
  });

  it("explicitly opens an offline row by asking again, reporting failures", async () => {
    fake.state.away = true;
    const remote = "chord://lab/project";
    localStorage.setItem("chord.workspace", JSON.stringify({ open: [remote, "/local"], active: "/local" }));
    const arriving = await restore();
    await vi.waitFor(() => expect(workspace.offline).toEqual([remote]));
    expect(await openPath(remote)).toBe(false);
    expect(workspace.error).toContain("arbitrary transport failure");
    expect(workspace.active).toBe("/local");
    fake.state.away = false;
    expect(await openPath(remote)).toBe(true);
    await Promise.all(arriving.values());
    expect(workspace.active).toBe(remote);
    expect(workspace.offline).toEqual([]);
    expect(workspace.open.filter((project) => project.path === remote)).toHaveLength(1);
  });

  it("lets the user permanently close an offline project", async () => {
    fake.state.away = true;
    const remote = "chord://lab/project";
    localStorage.setItem("chord.workspace", JSON.stringify({ open: [remote, "/local"], active: "/local" }));
    await restore();
    await vi.waitFor(() => expect(workspace.offline).toEqual([remote]));
    close(remote);
    expect(untouched()).toBe(false);
    expect(stored().open).toEqual(["/local"]);
    fake.state.away = false;
    retryProjects("chord://lab");
    expect(workspace.open.map((project) => project.path)).toEqual(["/local"]);
  });

  it("describes them all at once and lists them in the stored order", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({
        open: ["/p/slow", "/gone", "/p/quick", "/p/middle"],
        active: "/p/middle",
      }),
    );
    fake.state.delays = { "/p/slow": 30, "/p/middle": 10, "/p/quick": 0 };
    await restore();
    expect(workspace.open.map((project) => project.path)).toEqual([
      "/p/slow",
      "/p/quick",
      "/p/middle",
    ]);
    expect(fake.state.mostAtOnce).toBe(3);
    expect(workspace.active).toBe("/p/middle");
  });

  it("puts the projects here in together, and does not wait for a host", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({
        open: ["/p/one", "chord://lab/srv/x", "/p/two"],
        active: "/p/two",
      }),
    );
    fake.state.delays = { "/p/one": 20, "chord://lab/srv/x": 120 };
    const sizes: number[] = [];
    const watch = setInterval(() => sizes.push(workspace.open.length), 2);
    const arriving = await restore();
    // Both local projects are there, in order, and the active one is chosen,
    // while the host has not answered.
    expect(workspace.open.map((project) => project.path)).toEqual([
      "/p/one",
      "/p/two",
    ]);
    expect(workspace.active).toBe("/p/two");
    expect([...arriving.keys()]).toEqual(["chord://lab/srv/x"]);
    await Promise.all(arriving.values());
    clearInterval(watch);
    // Never one local project without the other.
    expect(sizes.every((size) => size === 0 || size >= 2)).toBe(true);
    // The host's project takes its stored place between them.
    expect(workspace.open.map((project) => project.path)).toEqual([
      "/p/one",
      "chord://lab/srv/x",
      "/p/two",
    ]);
    expect(workspace.active).toBe("/p/two");
  });

  // Putting projects in front while the window opens is not the user
  // using them: when each was last used is what it was, for the remote
  // project that answers late and the local one in front meanwhile.
  it("leaves when each project was last used as it was", async () => {
    const hour = 3600 * 1000;
    const used = {
      "chord://lab/srv/x": Date.now() - 2 * hour,
      "/p/one": Date.now() - hour,
      "/p/two": Date.now() - 3 * hour,
    };
    localStorage.setItem("chord.used", JSON.stringify(used));
    loadUsed();
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({ open: ["chord://lab/srv/x", "/p/one", "/p/two"], active: "chord://lab/srv/x" }),
    );
    fake.state.delays = { "chord://lab/srv/x": 30 };
    const arriving = await restore();
    expect(workspace.active).toBe("/p/one");
    expect(projects.used).toEqual(used);
    await Promise.all(arriving.values());
    expect(workspace.active).toBe("chord://lab/srv/x");
    expect(projects.used).toEqual(used);
    expect(JSON.parse(localStorage.getItem("chord.used")!)).toEqual(used);
  });

  it("keeps a project on its way in what is stored, and after it arrives", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({
        open: ["/p/one", "chord://lab/srv/x", "/p/two"],
        active: "/p/two",
      }),
    );
    fake.state.delays = { "chord://lab/srv/x": 30 };
    const arriving = await restore();
    // A quit now loses nothing.
    expect(stored()).toEqual({
      open: ["/p/one", "chord://lab/srv/x", "/p/two"],
      active: "/p/two",
    });
    await Promise.all(arriving.values());
    expect(stored()).toEqual({
      open: ["/p/one", "chord://lab/srv/x", "/p/two"],
      active: "/p/two",
    });
  });

  it("drops a project on another machine from what is stored when it cannot be described", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({ open: ["/p/one", "chord://lab/gone"], active: "/p/one" }),
    );
    const arriving = await restore();
    await Promise.all(arriving.values());
    expect(stored()).toEqual({ open: ["/p/one"], active: "/p/one" });
  });

  it("puts a late project before one opened while it was on its way", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({ open: ["/p/zero", "chord://lab/srv/x", "/p/two"], active: "/p/zero" }),
    );
    fake.state.delays = { "chord://lab/srv/x": 30 };
    const arriving = await restore();
    await openPath("/p/asked");
    expect(stored().open).toEqual([
      "/p/zero",
      "chord://lab/srv/x",
      "/p/two",
      "/p/asked",
    ]);
    await Promise.all(arriving.values());
    expect(workspace.open.map((project) => project.path)).toEqual([
      "/p/zero",
      "chord://lab/srv/x",
      "/p/two",
      "/p/asked",
    ]);
    expect(workspace.active).toBe("/p/asked");
  });

  it("puts the first project in front while the stored one waits for its host", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({
        open: ["/p/one", "chord://lab/srv/x"],
        active: "chord://lab/srv/x",
      }),
    );
    fake.state.delays = { "chord://lab/srv/x": 30 };
    const arriving = await restore();
    expect(workspace.open).toHaveLength(1);
    expect(workspace.active).toBe("/p/one");
    // The stored one is still the one in front for the next start.
    expect(stored().active).toBe("chord://lab/srv/x");
    await Promise.all(arriving.values());
    expect(workspace.active).toBe("chord://lab/srv/x");
  });

  it("leaves the project chosen while the stored one waited in front", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({
        open: ["/p/one", "/p/two", "chord://lab/srv/x"],
        active: "chord://lab/srv/x",
      }),
    );
    fake.state.delays = { "chord://lab/srv/x": 30 };
    const arriving = await restore();
    await openPath("/p/two");
    expect(stored().active).toBe("/p/two");
    await Promise.all(arriving.values());
    expect(workspace.active).toBe("/p/two");
  });

  it("leaves the session chosen while the stored project waited in front", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({
        open: ["/p/one", "chord://lab/srv/x"],
        active: "chord://lab/srv/x",
      }),
    );
    fake.state.delays = { "chord://lab/srv/x": 30 };
    const arriving = await restore();
    const row = reopened("/p/one", "s1", "claude-code", null, null, null);
    select(row.key);
    flushSync();
    // A quit now starts the next time with this project in front.
    expect(stored().active).toBe("/p/one");
    await Promise.all(arriving.values());
    expect(workspace.active).toBe("/p/one");
    expect(sessions.active).toBe(row.key);
  });

  it("stores a project opened by hand while on its way only once", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({
        open: ["/p/one", "chord://lab/srv/x"],
        active: "/p/one",
      }),
    );
    fake.state.delays = { "chord://lab/srv/x": 40 };
    const arriving = await restore();
    fake.state.delays = {};
    await openPath("chord://lab/srv/x");
    expect(stored().open).toEqual(["/p/one", "chord://lab/srv/x"]);
    await Promise.all(arriving.values());
    expect(stored().open).toEqual(["/p/one", "chord://lab/srv/x"]);
  });

  it("activates the first project when the stored one cannot be described", async () => {
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({ open: ["/p/one", "/gone"], active: "/gone" }),
    );
    await restore();
    expect(workspace.open.map((project) => project.path)).toEqual(["/p/one"]);
    expect(workspace.active).toBe("/p/one");
  });
});

describe("projects kept from ssh", () => {
  const KEPT = "ssh://ada@lab/srv/x";
  const store = (open: string[], active: string | null) =>
    localStorage.setItem("chord.workspace", JSON.stringify({ open, active }));

  it("are listed apart without asking the core for them", async () => {
    const asked = vi.spyOn(fake.core, "projectInfo");
    store(["/p/one", KEPT, KEPT, "/p/two"], "/p/one");
    await restore();
    expect(workspace.leftover).toEqual([KEPT]);
    expect(workspace.open.map((project) => project.path)).toEqual(["/p/one", "/p/two"]);
    expect(asked.mock.calls.map(([path]) => path)).toEqual(["/p/one", "/p/two"]);
    asked.mockRestore();
  });

  it("stay in what is stored until removed", async () => {
    store(["/p/one", KEPT], "/p/one");
    await restore();
    await openPath("/p/two");
    expect(stored().open).toEqual(["/p/one", "/p/two", KEPT]);
    removeLeftover(KEPT);
    expect(workspace.leftover).toEqual([]);
    expect(stored().open).toEqual(["/p/one", "/p/two"]);
  });

  it("take what this machine kept of their sessions with them when removed", async () => {
    const other = "/p/one";
    store([other, KEPT], other);
    sessions.mine = { [KEPT]: ["c1"], [other]: ["c2"] };
    sessions.tokens = {
      c1: { token: "t1", project: KEPT },
      c3: { token: "t3", project: KEPT },
      c2: { token: "t2", project: other },
    };
    sessions.names = { c1: "Lab work", c3: "More lab", c2: "Here" };
    sessions.own = { c1: true, c2: true };
    sessions.workflows = { c1: { workflow: null, told: null, project: KEPT } };
    await restore();
    removeLeftover(KEPT);
    await Promise.resolve();
    expect(sessions.mine).toEqual({ [other]: ["c2"] });
    expect(Object.keys(sessions.tokens)).toEqual(["c2"]);
    expect(sessions.names).toEqual({ c2: "Here" });
    expect(sessions.own).toEqual({ c2: true });
    expect(sessions.workflows).toEqual({});
    expect(JSON.parse(localStorage.getItem("chord.mine")!)).toEqual({ [other]: ["c2"] });
    expect(Object.keys(JSON.parse(localStorage.getItem("chord.tokens")!))).toEqual(["c2"]);
  });

  it("leave the front to another project", async () => {
    store([KEPT, "/p/one"], KEPT);
    await restore();
    expect(workspace.active).toBe("/p/one");
  });

  it("are kept where nothing else is open", async () => {
    store([KEPT], KEPT);
    await restore();
    expect(workspace.leftover).toEqual([KEPT]);
    expect(workspace.active).toBeNull();
  });
});

describe("what a project is called", () => {
  it("is the folder's name on its own", () => {
    workspace.open.push(repo("/home/ada/dev/one"));
    expect(projectLabel("/home/ada/dev/one")).toBe("one");
  });

  // Two checkouts of the same repository, told apart by where they are.
  it("takes as much of the path as tells two of the same name apart", () => {
    workspace.open.push(
      repo("/home/ada/work/main-truck"),
      repo("/home/ada/spike/main-truck"),
    );
    expect(projectLabel("/home/ada/work/main-truck")).toBe("work/main-truck");
    expect(projectLabel("/home/ada/spike/main-truck")).toBe("spike/main-truck");
  });

  it("goes as deep as it must", () => {
    workspace.open.push(repo("/a/x/main-truck"), repo("/b/x/main-truck"));
    expect(projectLabel("/a/x/main-truck")).toBe("a/x/main-truck");
    expect(projectLabel("/b/x/main-truck")).toBe("b/x/main-truck");
  });

  it("reads past a remote's host and a Windows drive", () => {
    workspace.open.push(
      repo("chord://lab/srv/demo"),
      repo("C:\\Users\\ada\\dev\\demo"),
    );
    expect(projectLabel("chord://lab/srv/demo")).toBe("srv/demo");
    expect(projectLabel("C:\\Users\\ada\\dev\\demo")).toBe("dev/demo");
  });

  // The machine's name stands beside a remote one, and the paths say nothing.
  it("is the folder's name at the same path on two machines", () => {
    workspace.open.push(repo("/home/ada/dev/harbor"), repo("chord://studio/home/ada/dev/harbor"));
    expect(projectLabel("/home/ada/dev/harbor")).toBe("harbor");
    expect(projectLabel("chord://studio/home/ada/dev/harbor")).toBe("harbor");
  });

  it("is still told apart from a third at another path", () => {
    workspace.open.push(repo("/a/harbor"), repo("chord://studio/a/harbor"), repo("/b/harbor"));
    expect(projectLabel("chord://studio/a/harbor")).toBe("a/harbor");
    expect(projectLabel("/b/harbor")).toBe("b/harbor");
  });

  it("is the folder's name for a path that is not open", () => {
    expect(projectLabel("/home/ada/dev/elsewhere")).toBe("elsewhere");
  });
});

describe("folders asked for from outside the window", () => {
  const open = () => workspace.open.map((project) => project.path);

  // Started from a terminal: the folder waits for the workspace the window
  // had last time, and is the one left in front.
  it("open once the stored workspace is back, in front", async () => {
    let finish = () => {};
    const restored = new Promise<void>((resolve) => (finish = resolve));
    fake.state.waiting = ["/home/ada/dev/asked"];
    followOpenRequests(restored);
    await Promise.resolve();
    expect(open()).toEqual([]);

    workspace.open.push(repo("/home/ada/dev/demo"));
    workspace.active = "/home/ada/dev/demo";
    finish();
    await vi.waitFor(() => expect(workspace.active).toBe("/home/ada/dev/asked"));
    expect(open()).toEqual(["/home/ada/dev/demo", "/home/ada/dev/asked"]);
  });

  it("open as they are asked for, an open one brought forward", async () => {
    followOpenRequests(Promise.resolve());
    await vi.waitFor(() => expect(fake.state.told).not.toBeNull());

    for (const path of ["/home/ada/dev/one", "/home/ada/dev/two", "/home/ada/dev/one"]) {
      fake.state.waiting.push(path);
      fake.state.told!();
      await vi.waitFor(() => expect(workspace.active).toBe(path));
    }
    expect(open()).toEqual(["/home/ada/dev/one", "/home/ada/dev/two"]);
  });

  it("stop being listened for when the window is done", async () => {
    const stop = followOpenRequests(Promise.resolve());
    await vi.waitFor(() => expect(fake.state.told).not.toBeNull());
    stop();
    expect(fake.state.told).toBeNull();
  });
});

describe("closing a project", () => {
  it("closes the browser tabs the project owned", () => {
    workspace.open.push(repo("/one"));
    workspace.active = "/one";
    close("/one");
    expect(fake.state.tabsClosed).toEqual([{ kind: "project", path: "/one" }]);
  });
});

describe("starting a session", () => {
  beforeEach(() => {
    reset();
    resetSessions();
    resetProjects();
  });

  // Starting one is the user using the project, from the pane or the
  // palette alike.
  it("counts its project as used", () => {
    workspace.open.push(
      { path: "/a", name: "a", repository: "/a", isGit: true },
      { path: "/b", name: "b", repository: "/b", isGit: true },
    );
    workspace.active = "/a";
    startSession("/b");
    expect(workspace.active).toBe("/b");
    expect(sessions.all.map((session) => session.project)).toEqual(["/b"]);
    expect(Date.now() - projects.used["/b"]).toBeLessThan(1000);
    expect(projects.used["/a"]).toBeUndefined();
  });
});
