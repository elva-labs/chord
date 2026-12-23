import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountOverview, RelayMachine, RelayMachines } from "$lib/core";

const fake = {
  read: { relay: { state: "off" }, machines: [] } as RelayMachines,
  looks: 0,
  fails: false,
  changed: null as (() => void) | null,
  account: null as ((overview: AccountOverview) => void) | null,
};

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    relayMachines: async () => {
      if (fake.fails) throw new Error("relay unavailable");
      return fake.read;
    },
    relayLook: async () => {
      fake.looks += 1;
    },
    onRelayChanged: async (handler: () => void) => {
      fake.changed = handler;
      return () => {};
    },
    onAccountChanged: async (handler: (overview: AccountOverview) => void) => {
      fake.account = handler;
      return () => {};
    },
  }),
}));

const { apart, apartAtStart, atStart, followRelay, platformWord, relay, relayName, resetRelay, sameAsThis, stateWords } = await import(
  "$lib/relay.svelte"
);
const { chordAccount } = await import("$lib/chordAccount.svelte");

function machine(over: Partial<RelayMachine>): RelayMachine {
  return {
    device: "d-lab",
    machine: "m-lab",
    name: "lab",
    platform: "linux",
    state: "online",
    choosable: true,
    chordVersion: "1.0.0",
    lastSeen: 0,
    ...over,
  };
}

beforeEach(() => {
  resetRelay();
  chordAccount.overview.machineName = "Ada's MacBook Pro";
  fake.read = { relay: { state: "off" }, machines: [] };
  fake.looks = 0;
  fake.fails = false;
});

describe("the relay list", () => {
  it("ends discovery on a failed first read and takes the next answer", async () => {
    fake.fails = true;
    await followRelay();
    expect(relay.standing.state).toBe("unavailable");
    fake.fails = false;
    fake.read = { relay: { state: "connected" }, machines: [machine({})] };
    fake.changed!();
    await vi.waitFor(() => expect(relay.machines).toHaveLength(1));
    expect(relay.standing.state).toBe("connected");
  });

  it("lists nothing while the relay is off", async () => {
    await followRelay();
    expect(relay.standing.state).toBe("off");
    expect(relay.machines).toEqual([]);
  });

  it("reads again when the app says it changed, keeping names once the list empties", async () => {
    await followRelay();
    fake.read = { relay: { state: "connected" }, machines: [machine({})] };
    fake.changed!();
    await vi.waitFor(() => expect(relay.machines).toHaveLength(1));
    expect(relayName("m-lab")).toBe("lab");

    fake.read = { relay: { state: "waiting" }, machines: [] };
    fake.changed!();
    await vi.waitFor(() => expect(relay.machines).toEqual([]));
    expect(relayName("m-lab")).toBe("lab");
  });

  it("keeps the account's phones apart from the machines", async () => {
    fake.read = {
      relay: { state: "connected" },
      machines: [machine({}), machine({ device: "d-pixel", machine: null, name: "Pixel 9", platform: "android", state: "closed" })],
    };
    await followRelay();
    expect(relay.machines.map((one) => one.device)).toEqual(["d-lab"]);
    expect(relay.phones.map((one) => one.device)).toEqual(["d-pixel"]);
  });

  it("looks again on a sign-in, not on the first overview", async () => {
    await followRelay();
    fake.account!({ signedIn: false } as AccountOverview);
    expect(fake.looks).toBe(0);
    fake.account!({ signedIn: true } as AccountOverview);
    expect(fake.looks).toBe(1);
    fake.account!({ signedIn: true } as AccountOverview);
    expect(fake.looks).toBe(1);
  });

  it("reads again when the core read the machines again for a rename on the account", async () => {
    fake.read = { relay: { state: "connected" }, machines: [machine({ name: "Ada's MacBook Pro" })] };
    await followRelay();
    expect(relayName("m-lab")).toBe("the other Ada's MacBook Pro");

    fake.read = { relay: { state: "connected" }, machines: [machine({ name: "Home MacBook" })] };
    fake.account!({ signedIn: true, machinesRead: 0 } as AccountOverview);
    await Promise.resolve();
    expect(relayName("m-lab")).toBe("the other Ada's MacBook Pro");
    fake.account!({ signedIn: true, machinesRead: 1 } as AccountOverview);
    await vi.waitFor(() => expect(relayName("m-lab")).toBe("Home MacBook"));
  });
});

describe("what the picker says of a machine", () => {
  const now = 1_000_000_000_000;

  it("names the platform", () => {
    expect(platformWord("macos")).toBe("Mac");
    expect(platformWord("linux")).toBe("Linux");
  });

  it("says where it stands", () => {
    expect(stateWords(machine({}), now)).toBe("Online");
    expect(stateWords(machine({ state: "update" }), now)).toBe("Needs an update");
    expect(stateWords(machine({ state: "app_update" }), now)).toBe("Needs this app updated");
    expect(stateWords(machine({ state: "closed" }), now)).toBe("Doesn't let others open it");
    expect(stateWords(machine({ state: "offline", lastSeen: now / 1000 - 3 * 86400 }), now)).toBe(
      "Offline, last seen 3 days ago",
    );
    expect(stateWords(machine({ state: "asleep", lastSeen: now / 1000 - 40 * 60 }), now)).toBe(
      "Asleep, last seen 40 min ago",
    );
    expect(stateWords(machine({ state: "asleep", lastSeen: now / 1000 }), now)).toBe("Asleep");
  });
});

describe("another machine's name", () => {
  it("reads as the other one where it is the same as this machine's", () => {
    expect(sameAsThis("Ada's MacBook Pro")).toBe(true);
    expect(sameAsThis(" ada's macbook pro ")).toBe(true);
    expect(apart("Ada's MacBook Pro")).toBe("the other Ada's MacBook Pro");
    expect(apartAtStart("Ada's MacBook Pro")).toBe("The other Ada's MacBook Pro");
  });

  it("stays as it is where it differs", () => {
    expect(sameAsThis("Home MacBook")).toBe(false);
    expect(apart("Home MacBook")).toBe("Home MacBook");
    expect(apartAtStart("lab")).toBe("Lab");
  });

  it("takes a capital at a sentence's start only where the window's words lead it", () => {
    expect(atStart("the other Ada's MacBook Pro")).toBe("The other Ada's MacBook Pro");
    expect(atStart("another machine")).toBe("Another machine");
    expect(atStart("lab")).toBe("lab");
  });

  it("is shown apart wherever the device list's name is", async () => {
    fake.read = { relay: { state: "connected" }, machines: [machine({ name: "Ada's MacBook Pro" })] };
    await followRelay();
    expect(relayName("m-lab")).toBe("the other Ada's MacBook Pro");
    // Renamed here, the other machine's name is its own again.
    chordAccount.overview.machineName = "Studio";
    expect(relayName("m-lab")).toBe("Ada's MacBook Pro");
  });
});

it("shows discovery as looking and never as refusal", () => {
  expect(stateWords(machine({ state: "offline", looking: true }), Date.now())).toBe("Looking for this machine…");
  expect(stateWords(machine({ state: "offline" }), Date.now())).toMatch(/^Offline/);
});
