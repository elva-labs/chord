import { flushSync } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: string[] = [];
/** Where the conversation a row was brought on to is kept. */
const of: (object | undefined)[] = [];
const handles: Record<string, string> = {};
type Row = { key: string; id: string | null; token: string; project: string; status: string; unread: boolean; ptyId: string | null; detached?: boolean };
const rows: Row[] = [];
const shells: { key: string; ptyId: string | null; project: string; session: string | null }[] = [];
const open = new SvelteSet<string>();
const offline = new SvelteSet<string>();
let startedListener: (entry: ReturnType<typeof started>) => void = () => {};
let projectListener = (_path: string) => {};
const running: unknown[] = [];

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    remoteClient: async () => ({ client: "c-laptop", label: "laptop" }),
    onClients: async () => () => {},
    onPtySized: async () => () => {},
    onPhoneProject: async (listen: typeof projectListener) => { projectListener = listen; return () => {}; },
    onStarted: async (listener: typeof startedListener) => {
      startedListener = listener;
      return () => {};
    },
    remoteRunning: async (host: string | null) => {
      calls.push(`running ${host}`);
      return running;
    },
  }),
}));

vi.mock("$lib/integrated.svelte", () => ({
  handleOf: (key: string) => handles[key] ?? null,
  reattach: async (key: string, handle: string, _spoken: boolean, attachment: { conversation?: string; of?: object }) => {
    of.push(attachment.of);
    calls.push(`reattach ${key} ${handle}${attachment.conversation === undefined ? "" : ` on ${attachment.conversation}`}`);
    handles[key] = handle;
    return "up";
  },
  followElsewhere: async (key: string, handle: string, conversation?: string, kept?: object) => {
    of.push(kept);
    calls.push(`follow ${key} ${handle}${conversation === undefined ? "" : ` on ${conversation}`}`);
    handles[key] = handle;
    return "up";
  },
}));

vi.mock("$lib/sessions.svelte", () => ({
  isDetached: (row: Row) => row.detached === true,
  sessions: {
    get all() {
      return rows;
    },
  },
  reopened: (project: string, id: string | null, _agent: string, ...rest: unknown[]) => {
    const token = (rest[6] as string | null) ?? `t-${rows.length}`;
    const row: Row = { key: `k${rows.length}`, id, token, project, status: "dormant", unread: false, ptyId: null };
    rows.push(row);
    calls.push(`row ${row.key} ${rest[3]} ${id}`);
    return row;
  },
  takeUpTerminal: (key: string, pty: string) => void calls.push(`terminal ${key} ${pty}`),
  takingUpPty: () => null,
}));

vi.mock("$lib/terminals.svelte", () => ({
  terminals: {
    get all() {
      return shells;
    },
  },
  takeUp: (owner: { project: string; session: string | null }, ptyId: string) => {
    shells.push({ key: `s${shells.length}`, ptyId: null, project: owner.project, session: owner.session });
    calls.push(`shell ${owner.session} ${ptyId}`);
    return shells[shells.length - 1];
  },
  takingUpShell: () => null,
}));

vi.mock("$lib/projects.svelte", () => ({
  touch: (path: string) => calls.push(`used ${path}`),
}));

vi.mock("$lib/workspace.svelte", () => ({
  openProject: async (path: string, where: string) => {
    calls.push(`open ${where} ${path}`);
    open.add(path);
    return path;
  },
  isOpen: (path: string) => open.has(path) && !offline.has(path),
  workspace: {
    get open() { return [...open].map((path) => ({ path })); },
    get offline() { return [...offline]; },
  },
}));

import { resetGoingOn, takeStoredContinuations } from "$lib/goingOn.svelte";
import { emptySessionStore } from "$lib/sessionStore";
import { followClients, adopt, adoptFrom, elsewhere, heardClients, othersNamed, resetClients } from "$lib/clients.svelte";

const PROJECT = "chord://box/srv/api";
const me = { client: "c-laptop", label: "laptop" };
const studio = { client: "c-studio", label: "studio" };

function started(over: Record<string, unknown> = {}, about: Record<string, unknown> = {}) {
  return {
    id: "chord://box#int-4",
    kind: "integrated" as const,
    startedBy: studio,
    sessionId: "conv-1",
    about: { kind: "integrated" as const, project: PROJECT, agent: "claude-code" as const, token: "tok-1", ...about },
    ...over,
  };
}

beforeEach(() => {
  calls.length = 0;
  of.length = 0;
  rows.length = 0;
  resetGoingOn();
  shells.length = 0;
  running.length = 0;
  for (const key of Object.keys(handles)) delete handles[key];
  open.clear();
  offline.clear();
  open.add(PROJECT);
  resetClients(me, true);
});

describe("another computer's starts", () => {
  it("become an unread row taken up by its handle", () => {
    expect(adopt(started())).toBe("adopted");
    expect(calls).toEqual(["row k0 integrated conv-1", "reattach k0 chord://box#int-4"]);
    expect(rows[0].unread).toBe(true);
    expect(rows[0].token).toBe("tok-1");
  });

  it("adopts a phone start before the agent names the conversation", () => {
    expect(adopt(started({ sessionId: null }, { phoneStart: true }))).toBe("adopted");
    expect(calls).toEqual(["row k0 integrated null", "reattach k0 chord://box#int-4"]);
    expect(rows[0].token).toBe("tok-1");
  });

  it("are taken up once however often they are told", () => {
    adopt(started());
    expect(adopt(started())).toBeNull();
    expect(rows).toHaveLength(1);
  });

  it("are left alone in a project not open here", () => {
    open.clear();
  offline.clear();
    expect(adopt(started())).toBeNull();
    expect(rows).toHaveLength(0);
  });

  it("are left alone where this computer started them, or nothing was said of them", () => {
    expect(adopt(started({ startedBy: me }))).toBeNull();
    expect(adopt(started({ about: null }))).toBeNull();
    expect(adopt(started({ startedBy: undefined }))).toBeNull();
    expect(rows).toHaveLength(0);
  });

  it("are left alone where the project is on another machine than the run", () => {
    for (const project of ["chord://boxen/srv/api", "/srv/api", "chord://other/srv/api"]) {
      open.add(project);
      expect(adopt(started({}, { project }))).toBeNull();
      const shell = { id: "chord://box#pty-2", kind: "pty" as const, startedBy: studio, about: { kind: "shell" as const, project } };
      expect(adopt(shell)).toBeNull();
    }
    expect(rows).toHaveLength(0);
    expect(shells).toHaveLength(0);
  });

  it("started again on another machine leave the row holding the token alone", () => {
    adopt(started());
    open.add("chord://boxen/srv/api");
    rows[0].project = "chord://boxen/srv/api";
    expect(adopt(started({ id: "chord://box#int-9" }, { project: "chord://boxen/srv/api" }))).toBeNull();
    expect(calls.at(-1)).toBe("reattach k0 chord://box#int-4");
  });

  it("wait for a conversation id before a row is made", () => {
    expect(adopt(started({ sessionId: null }))).toBeNull();
    expect(adopt(started({ sessionId: null }, { id: "conv-2" }))).toBe("adopted");
    expect(rows[0].id).toBe("conv-2");
  });

  it("started again elsewhere are followed by the row holding the token", () => {
    adopt(started());
    expect(adopt(started({ id: "chord://box#int-9" }))).toBe("relinked");
    expect(calls.at(-1)).toBe("follow k0 chord://box#int-9");
    expect(rows).toHaveLength(1);
  });

  describe("with a row opened by hand before the session's own", () => {
    const two = () => {
      const row = (key: string, id: string, more = {}): Row => ({ key, id, token: "tok-1", project: PROJECT, status: "dormant", unread: false, ptyId: null, ...more });
      rows.push(row("hand", "conv-0", { detached: true }), row("own", "conv-1"));
    };

    it("go to the row whose conversation the start names", () => {
      two();
      expect(adopt(started())).toBe("adopted");
      expect(adopt(started({ id: "chord://box#int-5", sessionId: "conv-0" }))).toBe("adopted");
      expect(calls).toEqual(["reattach own chord://box#int-4", "reattach hand chord://box#int-5"]);
    });

    it("go by what the start was asked for before the agent names its conversation", () => {
      two();
      adopt(started({ sessionId: null }, { id: "conv-0" }));
      expect(calls).toEqual(["reattach hand chord://box#int-4"]);
    });

    it("bring the row on to the conversation the start names before the agent does", () => {
      const row = (key: string): Row => ({ key, id: "conv-0", token: "tok-1", project: PROJECT, status: "dormant", unread: false, ptyId: null });
      rows.push(row("own"));
      adopt(started({ sessionId: null }, { id: "conv-1", account: "Work" }));
      expect(calls).toEqual(["reattach own chord://box#int-4 on conv-1"]);
      expect(of).toEqual([{ agent: "claude-code", account: "Work" }]);
    });

    it("find the nearest row after two continuations away from this window", () => {
      two();
      const after = (from: string) => ({ from, took: from, back: null });
      takeStoredContinuations("box", {
        ...emptySessionStore(), continuations: { "conv-2": after("conv-1"), "conv-1": after("conv-0") },
      });
      adopt(started({ sessionId: "conv-2" }, { id: "conv-0" }));
      expect(calls).toEqual(["reattach own chord://box#int-4 on conv-2"]);
      expect(rows).toHaveLength(2);
    });

    it.each(["conv-0", "conv-2"])("leave a row opened by hand alone after two continuations from a start naming %s", (id) => {
      rows.push({ key: "hand", id: "conv-0", token: "tok-1", project: PROJECT, status: "dormant", unread: false, ptyId: null, detached: true });
      const after = (from: string) => ({ from, took: from, back: null });
      takeStoredContinuations("box", {
        ...emptySessionStore(), continuations: { "conv-2": after("conv-1"), "conv-1": after("conv-0") },
      });
      adopt(started({ sessionId: "conv-2" }, { id }));
      expect(rows.map(row => row.id)).toEqual(["conv-0", "conv-2"]);
      expect(rows[0]).toMatchObject({ key: "hand", detached: true, status: "dormant" });
    });

    it("go to the session's own row where none is named, or no row has it", () => {
      two();
      adopt(started({ sessionId: null }));
      expect(calls).toEqual(["reattach own chord://box#int-4"]);
      adopt(started({ id: "chord://box#int-6", sessionId: "conv-9" }));
      expect(calls.at(-1)).toBe("follow own chord://box#int-6 on conv-9");
    });

    it("that went on afresh go to the row they were started from, and bring it on", () => {
      two();
      expect(adopt(started({ sessionId: "conv-9" }, { id: "conv-0", account: "Work" }))).toBe("adopted");
      expect(calls).toEqual(["reattach hand chord://box#int-4 on conv-9"]);
      expect(of).toEqual([{ agent: "claude-code", account: "Work" }]);
    });

    it("that went on afresh make no second row where only the one opened by hand is open", () => {
      two();
      rows.splice(1, 1);
      expect(adopt(started({ sessionId: "conv-9" }, { id: "conv-0" }))).toBe("adopted");
      expect(calls).toEqual(["reattach hand chord://box#int-4 on conv-9"]);
      expect(rows).toHaveLength(1);
    });

    it("in a terminal make no second row", () => {
      two();
      const run = { id: "chord://box#pty-3", kind: "pty" as const, sessionId: "conv-9" };
      expect(adopt({ ...started({}, { kind: "terminal", id: "conv-0" }), ...run } as never)).toBeNull();
      expect(rows).toHaveLength(2);
    });

    it("stay with the row that has the run", () => {
      two();
      handles.hand = "chord://box#int-4";
      expect(adopt(started({ sessionId: null }))).toBeNull();
      expect(calls).toEqual([]);
    });
  });

  it("include shells, beside the session they were opened by", () => {
    adopt(started());
    const shell = { id: "chord://box#pty-2", kind: "pty" as const, startedBy: studio, about: { kind: "shell" as const, project: PROJECT, owner: "conv-1" } };
    expect(adopt(shell)).toBe("adopted");
    expect(calls.at(-1)).toBe("shell k0 chord://box#pty-2");
  });

  it("are asked of a machine once the window follows", async () => {
    running.push(started());
    resetClients(me, false);
    await adoptFrom("chord://box");
    expect(calls).toEqual([]);
    resetClients(me, true);
    await adoptFrom("chord://box");
    expect(calls).toContain("reattach k0 chord://box#int-4");
  });
});

describe("following clients during restore", () => {
  it("recovers a local phone start during restore exactly once by token", async () => {
    resetClients(me, false);
    open.clear();
    open.add("/local");
    let restored!: () => void;
    const ready = new Promise<void>(resolve => { restored = resolve; });
    const following = followClients(ready);
    const entry = started({ id: "int-7", sessionId: null }, { project: "/local", phoneStart: true });
    running.push(entry);
    expect(rows).toHaveLength(0);
    restored();
    const stop = await following;
    try {
      flushSync();
      await vi.waitFor(() => expect(calls).toContain("reattach k0 int-7"));
      expect(calls).toContain("running null");
      startedListener(entry);
      expect(rows).toMatchObject([{ project: "/local", token: "tok-1", unread: true }]);
    } finally {
      stop();
    }
  });

  it("follows ready machines while one is asleep and waits for each machine's own rows", async () => {
    const asleep = "chord://sleep/repo";
    open.add(asleep);
    offline.add(asleep);
    open.add("/local");
    let releaseBox!: () => void;
    let releaseSleep!: () => void;
    const boxBack = new Promise<void>((resolve) => (releaseBox = resolve));
    const sleepBack = new Promise<void>((resolve) => (releaseSleep = resolve));
    void boxBack.then(() => calls.push("own box"));
    void sleepBack.then(() => calls.push("own sleep"));
    const arrivals = new Map([[PROJECT, boxBack], [asleep, sleepBack]]);
    const stop = await followClients(Promise.resolve(), () => arrivals);
    flushSync();
    expect(calls).not.toContain("running chord://box");
    startedListener(started({ id: "local-handle" }, { project: "/local" }));
    expect(rows.some((row) => row.project === "/local")).toBe(true);
    releaseBox();
    await boxBack;
    flushSync();
    await vi.waitFor(() => expect(calls).toContain("running chord://box"));
    expect(calls.indexOf("own box")).toBeLessThan(calls.indexOf("running chord://box"));
    expect(calls).not.toContain("running chord://sleep");
    offline.delete(asleep);
    releaseSleep();
    await sleepBack;
    flushSync();
    await vi.waitFor(() => expect(calls).toContain("running chord://sleep"));
    expect(calls.indexOf("own sleep")).toBeLessThan(calls.indexOf("running chord://sleep"));
    stop();
  });
});

describe("the other computers", () => {
  it("are named where an action came from them and nowhere else", () => {
    expect(elsewhere(studio)).toBe("studio");
    expect(elsewhere(me)).toBeNull();
    expect(elsewhere(undefined)).toBeNull();
    expect(elsewhere({ client: "", label: "" })).toBeNull();
  });

  it("are listed per machine without this one", () => {
    expect(othersNamed("chord://box")).toBeNull();
    heardClients({ host: "chord://box", clients: [{ ...me, since: 1 }, { ...studio, since: 2 }] });
    expect(othersNamed("chord://box")).toBe("studio");
    heardClients({ host: "chord://box", clients: [{ ...studio, since: 2 }, { client: "c-3", label: "lab", since: 3 }, { client: "c-4", label: "mini", since: 4 }] });
    expect(othersNamed("chord://box")).toBe("studio, lab and mini");
  });
});

it("opens a phone project in the background and adopts a start that arrived first", async () => {
  const stop = await followClients(Promise.resolve());
  try {
    flushSync();
    const entry = started({ id: "int-8", sessionId: null }, { project: "/new", phoneStart: true });
    startedListener(entry);
    expect(rows).toHaveLength(0);
    running.push(entry);
    projectListener("/new");
    flushSync();
    expect(calls).toContain("open background /new");
    await vi.waitFor(() => expect(calls).toContain("reattach k0 int-8"));
    expect(calls).toContain("used /new");
    expect(rows).toMatchObject([{ project: "/new", token: "tok-1", unread: true }]);
  } finally { stop(); }
});
