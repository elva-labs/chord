import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: string[] = [];
const make = vi.fn(async (place: string, name: string) => ({
  path: `${place || "/home/user"}/${name}`,
  taken: name === "taken",
}));

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    relayLook: async () => {
      calls.push("look");
    },
    relayMachines: async () => ({
      relay: { state: "connected" },
      machines: [{ device: "d-lab", machine: "m-lab", name: "lab", state: "online", choosable: true }],
    }),
    relayOpen: async (device: string) => {
      calls.push(`open ${device}`);
      if (device !== "d-lab") throw new Error("the machine is not connected");
      return { host: "chord://m-lab", version: "0.1.0", canCreateProject: true };
    },
    createProject: make,
    pickProject: async () => "/work",
    sessionStoreGet: async () => null,
    remoteDirs: async (host: string, path: string) => {
      if (path.endsWith("/gone")) throw new Error("Missing");
      const base = path === "" ? `${host}/home/ada` : path;
      return { path: base, dirs: [{ name: "dev", path: `${base}/dev` }] };
    },
    projectInfo: async (path: string) => ({
      path,
      name: path.split("/").pop(),
      repository: path,
      isGit: true,
    }),
  }),
}));

import { touch } from "$lib/projects.svelte";
import {
  browse, changePlace, choose, closeRemote, createProject, editName, machineName,
  openMachine, openNewProject, openRemote, remote, resetRemote, switchChoice, usePlace,
} from "$lib/remote.svelte";
import { readRelay, relay, resetRelay, standingWords } from "$lib/relay.svelte";
import { reset as resetWorkspace, workspace } from "$lib/workspace.svelte";

beforeEach(() => {
  make.mockClear();
  calls.length = 0;
  resetRemote();
  resetRelay();
  resetWorkspace();
});

describe("what a machine is called", () => {
  it("is named by the device list, and by ssh's name where it is kept from ssh", async () => {
    expect(machineName("chord://m-lab")).toBe("another machine");
    await readRelay();
    expect(machineName("chord://m-lab")).toBe("lab");
    expect(machineName("ssh://ada@box")).toBe("box");
    expect(machineName("ssh://box")).toBe("box");
  });
});

describe("the dialog", () => {
  it("asks who is there as it opens, and browses the machine picked", async () => {
    openRemote();
    expect(remote.open).toBe(true);
    expect(remote.step).toBe("pick");
    expect(calls).toEqual(["look"]);
    await vi.waitFor(() => expect(relay.machines).toHaveLength(1));
    await openMachine("d-lab");
    expect(calls).toContain("open d-lab");
    expect(remote.target).toBe("chord://m-lab");
    expect(remote.step).toBe("browse");
    expect(remote.listing?.path).toBe("chord://m-lab/home/ada");
    await browse(remote.listing!.dirs[0].path);
    expect(remote.listing?.path).toBe("chord://m-lab/home/ada/dev");
  });

  it("stays on the list with why when a machine does not open", async () => {
    openRemote();
    await openMachine("d-gone");
    expect(remote.error).toContain("not connected");
    expect(remote.step).toBe("pick");
    expect(remote.busy).toBe(false);
  });

  it("opens the chosen folder as a project and closes", async () => {
    openRemote();
    await openMachine("d-lab");
    await choose("chord://m-lab/home/ada/dev");
    expect(remote.open).toBe(false);
    expect(workspace.open.map((project) => project.path)).toEqual(["chord://m-lab/home/ada/dev"]);
    expect(workspace.open[0].name).toBe("dev");
  });
});

describe("new projects", () => {
  it("starts beside the last project used on each machine", async () => {
    await choose("/work/one");
    await choose("/else/two");
    await choose("chord://m-lab/srv/service");
    touch("/work/one", 200);
    touch("/else/two", 100);
    openNewProject();
    expect(remote.place).toBe("/work");
    openRemote();
    await openMachine("d-lab");
    switchChoice("new");
    expect(remote.place).toBe("chord://m-lab/srv");
    editName("web");
    await changePlace();
    await browse("chord://m-lab/srv/service");
    usePlace();
    expect(remote.place).toBe("chord://m-lab/srv");
    await createProject();
    expect(workspace.active).toBe("chord://m-lab/srv/web");
  });

  it("can pick a new place from home when the previous folder is gone", async () => {
    openRemote();
    await openMachine("d-lab");
    switchChoice("new");
    usePlace("chord://m-lab/gone");
    editName("shop");
    await changePlace();
    expect(remote.step).toBe("place");
    expect(remote.listing?.path).toBe("chord://m-lab/home/ada");
    expect(remote.error).toContain("moved or been deleted");
    usePlace(remote.listing!.path);
    expect(remote.error).toBeNull();
    expect(remote.name).toBe("shop");
    expect(remote.place).toBe("chord://m-lab/home/ada");
  });

  it("keeps the name on a change and clears a collision on edit", async () => {
    openNewProject();
    expect(remote.place).toBe("");
    await createProject();
    expect(make).not.toHaveBeenCalled();
    editName("  taken ");
    await changePlace();
    await createProject();
    expect(make).toHaveBeenCalledWith("/work", "taken");
    expect(remote.name).toBe("taken");
    expect(remote.taken).toBe("/work/taken");
    expect(workspace.open).toHaveLength(0);
    editName("new");
    expect(remote.taken).toBeNull();
    await createProject();
    expect(workspace.active).toBe("/work/new");
  });

  it("ignores a second submit and a result after closing", async () => {
    openNewProject();
    editName("work");
    const first = createProject();
    void createProject();
    closeRemote();
    openNewProject();
    await first;
    expect(make).toHaveBeenCalledTimes(1);
    expect(remote.open).toBe(true);
    expect(workspace.open).toHaveLength(0);
  });
});

describe("where the relay stands", () => {
  it("says why there is nothing to pick", () => {
    expect(standingWords(null).word).toBe("Connecting");
    relay.standing = { state: "signed_out" };
    expect(standingWords(null).line).toContain("Sign in to your Chord account");
    relay.standing = { state: "unavailable", detail: "No network." };
    expect(standingWords("ada").line).toBe("Chord's relay can't be reached now; it is tried again. No network.");
    relay.standing = { state: "connected" };
    expect(standingWords("ada").line).toContain("Signed in as ada.");
  });
});
