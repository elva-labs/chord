import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RemoteDaemon } from "$lib/core";

const calls: string[] = [];
/** What the app heard before the window started, and the window's ear. */
const app: { before: RemoteDaemon[] | Promise<RemoteDaemon[]>; hear: ((seen: RemoteDaemon) => void) | null } = {
  before: [],
  hear: null,
};

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    remoteRetire: async (host: string) => {
      calls.push(`retire ${host}`);
      return true;
    },
    remoteDaemons: async () => app.before,
    onRemoteDaemon: async (handler: (seen: RemoteDaemon) => void) => {
      app.hear = handler;
      return () => {};
    },
    aboutInfo: async () => ({ version: "0.9.4", os: "macOS", arch: "arm64", commit: null, osVersion: null }),
  }),
}));

import {
  addServer,
  followMachines,
  heardDaemon,
  isDesktop,
  learnDesktop,
  machines,
  putAway,
  putToastAway,
  resetMachines,
  retireIdle,
  stateOf,
  toastKey,
  updateCommands,
} from "$lib/machines.svelte";
import { relay, resetRelay } from "$lib/relay.svelte";
import { sessions, type Session } from "$lib/sessions.svelte";

const HOST = "chord://box";

function seen(extra: Partial<RemoteDaemon> = {}): RemoteDaemon {
  return {
    host: HOST,
    version: "0.9.3",
    waiting: null,
    installed: null,
    refused: null,
    running: null,
    at: 1_000,
    ...extra,
  };
}

beforeEach(() => {
  calls.length = 0;
  app.before = [];
  app.hear = null;
  localStorage.clear();
  resetMachines();
});

describe("where a machine's Chord stands", () => {
  it("reads each state from what the hello heard", () => {
    expect(stateOf(HOST)).toBeNull();
    heardDaemon(seen());
    expect(stateOf(HOST)).toBe("current");
    heardDaemon(seen({ waiting: "0.9.4" }));
    expect(stateOf(HOST)).toBe("waiting");
    heardDaemon(seen({ version: "0.8.2", waiting: "0.9.4", refused: "daemon" }));
    expect(stateOf(HOST)).toBe("restart");
    heardDaemon(seen({ version: "0.8.2", refused: "daemon" }));
    expect(stateOf(HOST)).toBe("update");
    heardDaemon(seen({ version: "1.0.0", refused: "app" }));
    expect(stateOf(HOST)).toBe("newer");
  });

  it("names the command the daemon was put there with, and both, labelled, where it did not say", () => {
    heardDaemon(seen({ installed: "brew" }));
    expect(updateCommands(HOST)).toEqual([{ label: null, command: "brew upgrade chord-remote" }]);
    heardDaemon(seen({ installed: "script" }));
    expect(updateCommands(HOST)).toEqual([
      {
        label: null,
        command: "curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh | sh",
      },
    ]);
    heardDaemon(seen());
    expect(updateCommands(HOST)).toEqual([
      { label: "With Homebrew", command: "brew upgrade chord-remote" },
      {
        label: "Otherwise",
        command: "curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh | sh",
      },
    ]);
  });
});

describe("the commands run on a machine from an app that is a pre-release", () => {
  const SCRIPT = "curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh";

  it("name the app's own version, which the latest stable release is not", () => {
    machines.app = "1.0.0-beta.48";
    const install = `${SCRIPT} | CHORD_VERSION=v1.0.0-beta.48 sh`;
    expect(addServer()).toEqual([{ label: null, command: `${install} && ~/.chord/bin/chord-remote sign-in` }]);
    heardDaemon(seen({ installed: "script" }));
    expect(updateCommands(HOST)).toEqual([{ label: null, command: install }]);
    machines.app = "1.0.0";
    expect(addServer()).toEqual([{ label: null, command: `${SCRIPT} | sh && ~/.chord/bin/chord-remote sign-in` }]);
    expect(updateCommands(HOST)).toEqual([{ label: null, command: `${SCRIPT} | sh` }]);
  });
});

describe("a machine's toast", () => {
  it("stays put away across what the same hello says again, as a reconnect does", () => {
    heardDaemon(seen({ waiting: "0.9.4" }));
    expect(putAway(HOST)).toBe(false);
    putToastAway(HOST);
    expect(putAway(HOST)).toBe(true);
    heardDaemon(seen({ waiting: "0.9.4", at: 2_000 }));
    expect(putAway(HOST)).toBe(true);
  });

  it("comes back when what it says changes", () => {
    heardDaemon(seen({ waiting: "0.9.4" }));
    putToastAway(HOST);
    heardDaemon(seen({ waiting: "0.9.5" }));
    expect(putAway(HOST)).toBe(false);
    putToastAway(HOST);
    heardDaemon(seen({ waiting: "0.9.5", refused: "daemon" }));
    expect(putAway(HOST)).toBe(false);
  });

  it("has nothing to say for a machine up to date", () => {
    heardDaemon(seen());
    expect(toastKey(HOST)).toBeNull();
    putToastAway(HOST);
    expect(machines.putAway).toEqual({});
  });
});

describe("what a machine was last seen with", () => {
  it("is kept across app starts", async () => {
    heardDaemon(seen({ version: "0.9.4", at: 5_000 }));
    resetMachines();
    const stop = await followMachines(() => false);
    expect(machines.seen[HOST]).toEqual({ version: "0.9.4", at: 5_000 });
    expect(machines.heard[HOST]).toBeUndefined();
    stop();
  });
});

describe("which of the account's machines are desktops", () => {
  const listed = (device: string, machine: string | null) =>
    ({ device, machine, name: device, platform: "darwin", state: "online", choosable: true, chordVersion: "0.9.3", lastSeen: 0 }) as const;

  it("is learned from a hello by device id, kept across app starts, and let go of when a daemon answers", async () => {
    resetRelay();
    relay.machines = [listed("d-studio", "studio")];
    let stop = await followMachines(() => false);
    heardDaemon(seen({ host: "chord://studio", installed: null }));
    await vi.waitFor(() => expect(machines.desktops).toEqual({ "d-studio": true }));
    stop();

    resetMachines();
    expect(isDesktop("d-studio", "chord://studio")).toBe(false);
    stop = await followMachines(() => false);
    expect(isDesktop("d-studio", "chord://studio")).toBe(true);
    heardDaemon(seen({ host: "chord://studio", installed: "relay" }));
    expect(isDesktop("d-studio", "chord://studio")).toBe(false);
    await vi.waitFor(() => expect(machines.desktops).toEqual({}));
    stop();
    resetRelay();
  });

  it("is not read from a hello that refused this app", () => {
    heardDaemon(seen({ host: "chord://lab", installed: null, refused: "daemon" }));
    expect(isDesktop("d-lab", "chord://lab")).toBe(false);
    learnDesktop("d-lab", true);
    expect(isDesktop("d-lab", "chord://lab")).toBe(true);
  });
});

describe("following the machines", () => {
  it("takes what the app heard before the window, then what it hears, and this app's version", async () => {
    let answer: (all: RemoteDaemon[]) => void = () => {};
    app.before = new Promise((resolve) => (answer = resolve));
    const following = followMachines(() => false);
    await vi.waitFor(() => expect(app.hear).not.toBeNull());
    app.hear!(seen({ version: "0.9.4", at: 3_000 }));
    answer([seen({ version: "0.9.3", waiting: "0.9.4", at: 2_000 })]);
    const stop = await following;
    expect(machines.heard[HOST].version).toBe("0.9.4");
    await vi.waitFor(() => expect(machines.app).toBe("0.9.4"));
    stop();
  });
});

describe("an update that goes in by itself", () => {
  it("asks an idle machine to step aside once for each waiting build", () => {
    heardDaemon(seen({ waiting: "0.9.4" }));
    retireIdle(() => false);
    expect(calls).toEqual([]);
    retireIdle(() => true);
    retireIdle(() => true);
    expect(calls).toEqual([`retire ${HOST}`]);
    heardDaemon(seen({ waiting: "0.9.5" }));
    retireIdle(() => true);
    expect(calls).toEqual([`retire ${HOST}`, `retire ${HOST}`]);
  });

  it("asks again once something there ran and ended, for a daemon that said no", () => {
    heardDaemon(seen({ waiting: "0.9.4" }));
    retireIdle(() => true);
    retireIdle(() => false);
    retireIdle(() => false);
    retireIdle(() => true);
    expect(calls).toEqual([`retire ${HOST}`, `retire ${HOST}`]);
  });

  it("leaves a machine with nothing waiting, or one being restarted, alone", () => {
    heardDaemon(seen());
    retireIdle(() => true);
    heardDaemon(seen({ waiting: "0.9.4" }));
    machines.restarting[HOST] = { to: "0.9.4", sessions: 0, shells: 0, busy: [], goes: [], asked: 1 };
    retireIdle(() => true);
    expect(calls).toEqual([]);
  });

  it("asks as soon as the last thing there ends", async () => {
    heardDaemon(seen({ waiting: "0.9.4" }));
    sessions.all = [{ key: "a" } as Session];
    const stop = await followMachines(() => sessions.all.length === 0);
    expect(calls).toEqual([]);
    sessions.all = [];
    await vi.waitFor(() => expect(calls).toEqual([`retire ${HOST}`]));
    stop();
  });
});
