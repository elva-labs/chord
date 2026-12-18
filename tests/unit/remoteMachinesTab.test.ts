import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import type { RelayMachine, RemoteDaemon } from "$lib/core";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));
vi.mock("$lib/persist", () => ({ persist: () => {} }));

const fake = { updates: [] as string[], desktop: false };

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    remoteHosts: async () => ({ configured: [], saved: [] }),
    relayUpdate: async (device: string) => {
      fake.updates.push(device);
      return fake.desktop ? { desktop: true } : { updated: "1.0.0-beta.24" };
    },
    onRemoteDaemon: async () => () => {},
    remoteDaemons: async () => [],
    aboutInfo: async () => ({ version: "1.0.0-beta.24" }),
    // The tab reads the list as it opens: it answers the machines the test
    // put in the store.
    relayMachines: async () => {
      const { relay } = await import("$lib/relay.svelte");
      return { relay: relay.standing, machines: [...relay.machines, ...relay.phones] };
    },
  }),
}));

const { default: RemoteMachinesTab } = await import("$lib/components/RemoteMachinesTab.svelte");
const { relay, resetRelay } = await import("$lib/relay.svelte");
const { followMachines, machines, resetMachines } = await import("$lib/machines.svelte");

const APP = "1.0.0-beta.24";

function machine(device: string, chordVersion: string, state: RelayMachine["state"] = "online"): RelayMachine {
  return { device, machine: `m-${device}`, name: device, platform: "linux", state, choosable: true, chordVersion, lastSeen: 0 };
}

function hear(device: string, seen: Partial<RemoteDaemon>) {
  const host = `chord://m-${device}`;
  machines.heard[host] = {
    host,
    version: "",
    waiting: null,
    installed: "relay",
    refused: null,
    running: null,
    at: 0,
    ...seen,
  };
}

function row(device: string) {
  const found = screen.getAllByTestId("machine-row").find((one) => one.dataset.device === device);
  if (found === undefined) throw new Error(`no row for ${device}`);
  return within(found);
}

beforeEach(() => {
  resetRelay();
  resetMachines();
  machines.app = APP;
  relay.standing = { state: "connected" };
  fake.updates = [];
  fake.desktop = false;
  localStorage.clear();
});

describe("where a machine through the account stands", () => {
  it("says Update available for an older release, and offers Update there under it", async () => {
    relay.machines = [machine("lab", "1.0.0-beta.22")];
    render(RemoteMachinesTab);
    const lab = row("lab");
    expect(lab.getByTestId("machine-state").textContent).toBe("Update available");
    expect(lab.getByTestId("machine-state").classList.contains("warn")).toBe(true);
    expect(lab.getByTestId("machine-inset").textContent).toContain("older than this app's 1.0.0-beta.24");
    await fireEvent.click(lab.getByTestId("machine-update"));
    await fireEvent.click(lab.getByTestId("machine-update-confirm"));
    await vi.waitFor(() => expect(lab.getByTestId("machine-update-said").textContent).toContain("Updated to Chord 1.0.0-beta.24"));
    expect(fake.updates).toEqual(["lab"]);
  });

  it("says Up to date on this app's version or a newer one", () => {
    relay.machines = [machine("same", APP), machine("ahead", "1.0.0")];
    render(RemoteMachinesTab);
    for (const device of ["same", "ahead"]) {
      expect(row(device).getByTestId("machine-state").textContent).toBe("Up to date");
      expect(row(device).queryByTestId("machine-inset")).toBeNull();
    }
  });

  it("tells a desktop on an older release to update Chord there, without Update there", () => {
    relay.machines = [machine("studio", "1.0.0-beta.22")];
    hear("studio", { version: "1.0.0-beta.22", installed: null });
    render(RemoteMachinesTab);
    const studio = row("studio");
    expect(studio.getByTestId("machine-state").textContent).toBe("Update available");
    expect(studio.getByTestId("machine-desktop").textContent).toContain("update Chord on studio");
    expect(studio.queryByTestId("machine-update")).toBeNull();
  });

  it.each([
    ["older", "online", "older than this app's 1.0.0-beta.24"],
    ["too old", "update", "too old for this app"],
  ] as const)("turns a desktop's refusal into the line to update Chord there, across starts, where it is %s", async (_, state, why) => {
    fake.desktop = true;
    relay.machines = [machine("studio", "1.0.0-beta.22", state)];
    const first = render(RemoteMachinesTab);
    await fireEvent.click(row("studio").getByTestId("machine-update"));
    await fireEvent.click(row("studio").getByTestId("machine-update-confirm"));
    const told = async () => {
      const line = await row("studio").findByTestId("machine-desktop");
      expect(line.textContent).toContain("update Chord on studio");
      expect(line.textContent).toContain(why);
      expect(row("studio").queryByTestId("machine-update")).toBeNull();
      expect(row("studio").getByTestId("machine-inset").textContent).not.toContain("chord-remote update");
    };
    await told();
    first.unmount();

    resetMachines();
    const stop = await followMachines(() => false);
    machines.app = APP;
    render(RemoteMachinesTab);
    await told();
    stop();
  });

  it("has no version word for a version missing or malformed", () => {
    relay.machines = [machine("blank", ""), machine("odd", "dev")];
    render(RemoteMachinesTab);
    for (const device of ["blank", "odd"]) {
      expect(row(device).queryByTestId("machine-state")).toBeNull();
      expect(row(device).queryByTestId("machine-inset")).toBeNull();
    }
  });

  it("offers Update there for a daemon heard on an older release", () => {
    relay.machines = [machine("lab", "1.0.0-beta.22")];
    hear("lab", { version: "1.0.0-beta.22", installed: "relay" });
    render(RemoteMachinesTab);
    expect(row("lab").getByTestId("machine-update")).toBeTruthy();
  });

  it("keeps Too old and Newer than this app as they are", () => {
    relay.machines = [machine("old", "0.9.0", "update"), machine("new", "2.0.0", "app_update")];
    render(RemoteMachinesTab);
    expect(row("old").getByTestId("machine-state").textContent).toBe("Too old");
    expect(row("old").getByTestId("machine-state").classList.contains("bad")).toBe(true);
    expect(row("old").getByTestId("machine-inset").textContent).toContain("too old for this app");
    expect(row("new").getByTestId("machine-state").textContent).toBe("Newer than this app");
  });
});
