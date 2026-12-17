import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: string[] = [];
const handles: Record<string, string> = {};
type Row = { key: string; id: string | null; token: string; project: string; status: string; unread: boolean; ptyId: string | null };
const rows: Row[] = [];
const shells: { key: string; ptyId: string | null; project: string; session: string | null }[] = [];
const open = new Set<string>();
const running: unknown[] = [];

vi.mock("$lib/core", () => ({
  core: () => ({
    remoteRunning: async (host: string) => {
      calls.push(`running ${host}`);
      return running;
    },
  }),
}));

vi.mock("$lib/integrated.svelte", () => ({
  handleOf: (key: string) => handles[key] ?? null,
  reattach: async (key: string, handle: string) => {
    calls.push(`reattach ${key} ${handle}`);
    handles[key] = handle;
    return "up";
  },
  readAgain: async (key: string, handle: string) => {
    calls.push(`read again ${key} ${handle}`);
    handles[key] = handle;
    return "up";
  },
  letGo: (handle: string) => calls.push(`let go ${handle}`),
}));

vi.mock("$lib/sessions.svelte", () => ({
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

vi.mock("$lib/workspace.svelte", () => ({
  isOpen: (path: string) => open.has(path),
  workspace: { open: [] },
}));

import { adopt, adoptFrom, elsewhere, heardClients, othersNamed, resetClients } from "$lib/clients.svelte";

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
  rows.length = 0;
  shells.length = 0;
  running.length = 0;
  for (const key of Object.keys(handles)) delete handles[key];
  open.clear();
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

  it("are taken up once however often they are told", () => {
    adopt(started());
    expect(adopt(started())).toBeNull();
    expect(rows).toHaveLength(1);
  });

  it("are left alone in a project not open here", () => {
    open.clear();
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
    // The run the row leaves is stopped: the session never runs twice.
    expect(calls.slice(-2)).toEqual(["read again k0 chord://box#int-9", "let go chord://box#int-4"]);
    expect(rows).toHaveLength(1);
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
