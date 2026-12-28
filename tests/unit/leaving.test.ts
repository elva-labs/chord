import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { editor } from "$lib/editor.svelte";
import {
  busyGoing,
  busyShells,
  closingAside,
  closingQuestion,
  leaveAsked,
  leaving,
  running,
  runningAside,
  runningAway,
  runningHere,
  runningQuestion,
} from "$lib/leaving.svelte";
import { relay, resetRelay } from "$lib/relay.svelte";
import { sessions, type Session } from "$lib/sessions.svelte";
import { create, reset as resetShells, started } from "$lib/terminals.svelte";
import { workspace } from "$lib/workspace.svelte";

const confirmed: string[] = [];
let under: Record<string, { pid: number; parent: number; name: string; command: string; started: number }[]> = {};
vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    leaveConfirmed: async (kind: string) => {
      confirmed.push(kind);
    },
    remoteStopChecked: async () => ({ run: "host", integrated: [], agents: ["one", "two", "late", "idle"], terminals: ["shell"] }),
    setRunning: async () => {},
    setUnsaved: async () => {},
    ptyProcesses: async (id: string) => under[id] ?? [],
  }),
}));

const NBSP = "\u00a0";

/** A shell of the project on screen, running on `ptyId`. */
function shell(ptyId: string) {
  const made = create({ project: workspace.active ?? "/p", session: null });
  started(made.key, ptyId);
  return made;
}

/** A row with only what the count reads. */
function row(
  status: Session["status"],
  needs: { unread?: boolean; permission?: boolean; working?: boolean; integrated?: boolean } = {},
) {
  return {
    key: `s${sessions.all.length + 1}`,
    kind: needs.integrated ? "integrated" : "terminal",
    status,
    unread: needs.unread ?? false,
    needs: needs.permission ? "permission" : null,
    working: needs.working ?? false,
  } as unknown as Session;
}

beforeEach(() => {
  confirmed.length = 0;
  under = {};
  resetShells();
  resetRelay();
  relay.names.box = "box";
  leaving.busy = [];
  workspace.active = "/p";
  workspace.open = [];
  sessions.all = [];
  sessions.active = null;
  editor.asking = null;
  editor.buffers = {};
});

describe("what closing the window takes", () => {
  it("counts only the sessions on a turn, and those of them waiting on a permission", () => {
    sessions.all = [
      row("running", { working: true }),
      row("running", { permission: true }),
      row("starting", { working: true }),
      row("running"),
      row("running", { unread: true }),
      row("dormant"),
      row("exited", { working: true }),
    ];
    expect(running()).toEqual({ count: 3, waiting: 1, restores: 0 });
  });

  it("counts as coming back only the waiting sessions that run in Chord", () => {
    sessions.all = [
      row("running", { permission: true }),
      row("running", { permission: true, integrated: true }),
      row("running", { working: true, integrated: true }),
    ];
    expect(running()).toEqual({ count: 3, waiting: 2, restores: 1 });
  });

  it("promises what a session asks comes back only for those that run in Chord", () => {
    expect(runningQuestion("quit", { count: 1, waiting: 1, restores: 0 }).detail).toBe(
      "The session is waiting on you. Quitting stops it.",
    );
    expect(runningQuestion("quit", { count: 3, waiting: 2, restores: 1 }).detail).toBe(
      "2 of the sessions are waiting on you, and what 1 of them asks comes back when Chord opens again. Quitting stops them.",
    );
    expect(runningQuestion("quit", { count: 2, waiting: 2, restores: 0 }).detail).toBe(
      "2 of the sessions are waiting on you. Quitting stops them.",
    );
  });

  it("counts nothing for sessions open at rest, so the window closes without asking", () => {
    sessions.all = [row("running"), row("starting"), row("running", { unread: true }), row("dormant")];
    expect(running()).toEqual({ count: 0, waiting: 0, restores: 0 });
  });

  it("says how many are working and what becomes of them, for the window and for a quit", () => {
    expect(runningQuestion("window", { count: 1, waiting: 0, restores: 0 })).toEqual({
      question: `Close the window with 1${NBSP}session working?`,
      detail: "Closing the window quits the app and stops it.",
      action: "Close window",
    });
    expect(runningQuestion("window", { count: 3, waiting: 2, restores: 2 }).detail).toBe(
      "2 of the sessions are waiting on you, and what they ask comes back when Chord opens again. Closing the window quits the app and stops them.",
    );
    expect(runningQuestion("quit", { count: 2, waiting: 1, restores: 1 })).toEqual({
      question: `Quit with 2${NBSP}sessions working?`,
      detail: "1 of the sessions is waiting on you, and what it asks comes back when Chord opens again. Quitting stops them.",
      action: "Quit",
    });
    expect(runningQuestion("window", { count: 1, waiting: 1, restores: 1 }).detail).toMatch(/^The session is waiting on you, and what it asks comes back when Chord opens again\. /);
    expect(runningQuestion("window", { count: 0, waiting: 0, restores: 0 }).question).toBe("Close the window?");
  });

  it("names the busy shells and what runs in them, alone or beside sessions", () => {
    const dev = { label: "shell 2", running: ["npm run dev"] };
    expect(runningQuestion("window", { count: 0, waiting: 0, restores: 0 }, [dev])).toEqual({
      question: `Close the window with 1${NBSP}busy shell running?`,
      detail: "“npm run dev” is running in shell 2. Closing the window quits the app and stops it.",
      action: "Close window",
    });
    expect(runningQuestion("window", { count: 1, waiting: 0, restores: 0 }, [dev]).question).toBe(
      `Close the window with 1${NBSP}session working and 1${NBSP}busy shell running?`,
    );
    expect(
      runningQuestion("quit", { count: 0, waiting: 0, restores: 0 }, [
        { label: "shell 1", running: ["npm run dev", "sleep 600"] },
      ]).detail,
    ).toBe(`“npm run dev” and 1${NBSP}more are running in shell 1. Quitting stops it.`);
    expect(
      runningQuestion("window", { count: 0, waiting: 0, restores: 0 }, [
        dev,
        { label: "shell 3", running: ["sleep 600"] },
        { label: "shell 1 in other", running: ["make"] },
      ]).detail,
    ).toBe(
      `“npm run dev” is running in shell 2, “sleep 600” in shell 3, and something in 1${NBSP}more. Closing the window quits the app and stops them.`,
    );
  });

  it("adds what is lost to the question about unsaved edits", () => {
    expect(runningAside({ count: 0, waiting: 0, restores: 0 })).toBe("");
    expect(runningAside({ count: 1, waiting: 0, restores: 0 })).toBe(` 1${NBSP}session is working, and stops with the app.`);
    expect(runningAside({ count: 2, waiting: 0, restores: 0 })).toBe(` 2${NBSP}sessions are working, and stop with the app.`);
    expect(runningAside({ count: 2, waiting: 0, restores: 0 }, [{ label: "shell 1", running: ["make"] }])).toBe(
      ` 2${NBSP}sessions are working, and 1${NBSP}busy shell is running, and stop with the app.`,
    );
    expect(runningAside({ count: 0, waiting: 0, restores: 0 }, [{ label: "shell 1", running: ["make"] }])).toBe(
      ` 1${NBSP}busy shell is running, and stops with the app.`,
    );
  });
});

describe("naming a busy shell", () => {
  /** A row with a title, in a project, with only what a name reads. */
  function titled(key: string, title: string, project = "/p") {
    const session = { key, project, title, resumedFrom: null, ordinal: 1 } as unknown as Session;
    sessions.all.push(session);
    return session;
  }

  function busy(owner: { project: string; session: string | null }, ptyId: string, command: string) {
    const made = create(owner);
    started(made.key, ptyId);
    under[ptyId] = [{ pid: 20, parent: 10, name: command.split(" ")[0], command, started: 1 }];
    return made;
  }

  it("says whose a shell not on screen is, for the window's question", async () => {
    titled("s1", "fix login");
    titled("s2", "docs");
    // Numbered within its project like any session, so its project is
    // named too.
    titled("s3", "docs", "/q");
    sessions.active = "s1";
    busy({ project: "/p", session: "s1" }, "pty-1", "npm run dev");
    busy({ project: "/p", session: "s2" }, "pty-2", "make watch");
    busy({ project: "/p", session: null }, "pty-3", "sleep 600");
    busy({ project: "/q", session: null }, "pty-4", "vite");
    busy({ project: "/q", session: "s3" }, "pty-5", "cargo watch");
    expect((await busyShells()).map((shell) => shell.label)).toEqual([
      "shell 1",
      "shell 1 of docs",
      "shell 1 of p",
      "shell 1 of q",
      "shell 1 of docs in q",
    ]);
  });

  it("reads only the shells a session or a project takes with it", async () => {
    titled("s1", "fix login");
    titled("s2", "docs");
    busy({ project: "/p", session: "s1" }, "pty-1", "npm run dev");
    busy({ project: "/p", session: "s2" }, "pty-2", "make watch");
    busy({ project: "/p", session: null }, "pty-3", "sleep 600");
    busy({ project: "/q", session: null }, "pty-4", "vite");
    const idle = create({ project: "/p", session: "s1" });
    started(idle.key, "pty-idle");
    expect(await busyGoing({ session: "s1" })).toEqual([{ label: "shell 1", running: ["npm run dev"] }]);
    expect(await busyGoing({ session: "gone" })).toEqual([]);
    expect(await busyGoing({ project: "/p" })).toEqual([
      { label: "shell 1 of fix login", running: ["npm run dev"] },
      { label: "shell 1 of docs", running: ["make watch"] },
      { label: "shell 1", running: ["sleep 600"] },
    ]);
  });

  it("asks before a session or a project goes in the window's words", () => {
    expect(closingQuestion("session", "fix login", [{ label: "shell 2", running: ["npm run dev"] }])).toEqual({
      question: `Close fix login with 1${NBSP}busy shell running?`,
      detail: "“npm run dev” is running in shell 2. Closing the session stops it.",
      action: "Close session",
    });
    expect(
      closingQuestion("project", "demo", [
        { label: "shell 1", running: ["sleep 600"] },
        { label: "shell 1 of docs", running: ["make watch", "tsc -w"] },
      ]),
    ).toEqual({
      question: `Close demo with 2${NBSP}busy shells running?`,
      detail: "“sleep 600” is running in shell 1, and “make watch” in shell 1 of docs. Closing the project stops them.",
      action: "Close project",
    });
    expect(closingAside("session", [])).toBe("");
    expect(closingAside("session", [{ label: "shell 1", running: ["make"] }])).toBe(
      ` 1${NBSP}busy shell is running, and stops with the session.`,
    );
    expect(closingAside("project", [{ label: "shell 1", running: ["a"] }, { label: "shell 2", running: ["b"] }])).toBe(
      ` 2${NBSP}busy shells are running, and stop with the project.`,
    );
  });
});

describe("the core holding the window back", () => {
  it("puts the question up while a session works", () => {
    sessions.all = [row("running", { working: true })];
    void leaveAsked({ kind: "window", generation: 1 });
    expect(editor.asking).toEqual({ kind: "leave", leave: "window", generation: 1 });
    expect(confirmed).toEqual([]);
  });

  it("lets the window go at once with only sessions at rest", async () => {
    sessions.all = [row("running"), row("running", { unread: true })];
    await leaveAsked({ kind: "window", generation: 6 });
    expect(editor.asking).toBeNull();
    expect(confirmed).toEqual(["window"]);
  });

  it("lets the window go at once when nothing would be lost by now", async () => {
    await leaveAsked({ kind: "quit", generation: 2 });
    expect(editor.asking).toBeNull();
    expect(confirmed).toEqual(["quit"]);
  });

  it("lets the window go at once with only idle shells open", async () => {
    shell("pty-idle");
    await leaveAsked({ kind: "window", generation: 3 });
    expect(editor.asking).toBeNull();
    expect(confirmed).toEqual(["window"]);
  });

  it("asks while a shell has something running, with no session, naming it", async () => {
    shell("pty-dev");
    under["pty-dev"] = [{ pid: 20, parent: 10, name: "npm", command: "npm run dev", started: 1 }];
    await leaveAsked({ kind: "window", generation: 4 });
    expect(editor.asking).toEqual({ kind: "leave", leave: "window", generation: 4 });
    expect(leaving.busy).toEqual([{ label: "shell 1", running: ["npm run dev"] }]);
    expect(confirmed).toEqual([]);
  });

  it("names a busy shell beside the sessions once it is read, the question already up", async () => {
    sessions.all = [row("running", { working: true })];
    shell("pty-dev");
    under["pty-dev"] = [{ pid: 20, parent: 10, name: "sleep", command: "sleep 600", started: 1 }];
    const asked = leaveAsked({ kind: "window", generation: 5 });
    expect(editor.asking).toEqual({ kind: "leave", leave: "window", generation: 5 });
    await asked;
    expect(leaving.busy).toEqual([{ label: "shell 1", running: ["sleep 600"] }]);
  });
});

describe("quitting with sessions on another machine", () => {
  const BOX = "chord://box";
  const preview = { run: "host", integrated: ["one", "two"], agents: [], terminals: [] };
  const there = (status: Session["status"], needs: Parameters<typeof row>[1] = {}) => {
    const made = row(status, needs);
    (made as { project: string }).project = `${BOX}/srv/api`;
    return made;
  };

  it("freezes only our active remote run ids before reading shells", async () => {
    sessions.all = [
      there("running", { working: true }),
      there("running", { permission: true }),
      there("running"),
      row("running", { working: true }),
    ];
    (sessions.all[3] as { project: string }).project = "/p";
    expect(runningHere()).toEqual({ count: 1, waiting: 0, restores: 0 });
    sessions.all[0].ptyId = BOX + "#one";
    sessions.all[1].ptyId = BOX + "#two";
    sessions.all[2].ptyId = BOX + "#idle";
    sessions.all.push({ ...there("running", { working: true }), ptyId: BOX + "#theirs" });
    const answer = runningAway(Promise.resolve([
      { label: "zsh", running: ["make"], host: BOX, id: "shell" },
      { label: "bash", running: ["make"], host: BOX, id: "foreign" },
    ]));
    sessions.all[0].ptyId = BOX + "#late";
    expect(await answer).toEqual([
      { host: BOX, count: 2, waiting: 1, shells: 1,
        preview: { run: "host", integrated: [], agents: ["one", "two"], terminals: ["shell"] } },
    ]);
  });

  it("says they keep running there, and offers to stop them first", () => {
    expect(runningQuestion("quit", { count: 0, waiting: 0, restores: 0 }, [], [{ host: BOX, count: 2, waiting: 1, shells: 0, preview }])).toEqual({
      question: `Quit with 2${NBSP}sessions running on box?`,
      detail: "1 is working and 1 is waiting on you. They keep running on box, and Chord picks them up when it opens again.",
      action: "Quit",
      stopAction: "Stop them and quit",
    });
  });

  it("says which stop here and which go on there", () => {
    expect(runningQuestion("quit", { count: 1, waiting: 0, restores: 0 }, [], [{ host: BOX, count: 2, waiting: 1, shells: 0, preview }])).toEqual({
      question: `Quit with 3${NBSP}sessions running?`,
      detail: "1 here is working and stops with the app. 2 on box keep running there, and Chord picks them up when it opens again.",
      action: "Quit",
      stopAction: "Stop all and quit",
    });
  });

  it("offers no stop for a machine out of reach, and says why", () => {
    expect(
      runningQuestion("quit", { count: 0, waiting: 0, restores: 0 }, [], [{ host: BOX, count: 1, waiting: 0, shells: 0, preview: null, unavailable: "offline" }]),
    ).toEqual({
      question: "Quit?",
      detail: "box is out of reach, so nothing there can be stopped from here.",
      action: "Quit",
    });
    const both = runningQuestion("quit", { count: 0, waiting: 0, restores: 0 }, [], [
      { host: BOX, count: 1, waiting: 0, shells: 0, preview: null, unavailable: "offline" },
      { host: "chord://lab", count: 1, waiting: 0, shells: 0, preview },
    ]);
    expect(both.stopAction).toBe("Stop them and quit");
    expect(both.detail).toContain("box is out of reach");
  });

  it("asks nothing new with only sessions here", () => {
    expect(runningQuestion("quit", { count: 1, waiting: 0, restores: 0 }).stopAction).toBeUndefined();
  });
});
