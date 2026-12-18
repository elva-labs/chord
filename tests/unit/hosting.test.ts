import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { HostingState } from "$lib/core";

const fake = {
  state: { open: false, keepAwake: false, heldAwake: false, attached: [] } as HostingState,
  calls: [] as string[],
  refuse: null as string | null,
  changed: null as (() => void) | null,
};

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    hostingState: async () => structuredClone(fake.state),
    hostingSet: async (open: boolean) => {
      fake.calls.push(`open ${open}`);
      if (fake.refuse !== null) throw new Error(fake.refuse);
      fake.state.open = open;
    },
    hostingKeepAwake: async (on: boolean) => {
      fake.calls.push(`keep awake ${on}`);
      fake.state.keepAwake = on;
    },
    hostingDisconnect: async (device: string) => {
      fake.calls.push(`disconnect ${device}`);
      fake.state.attached = fake.state.attached.filter((one) => one.device !== device);
    },
    onHostingChanged: async (handler: () => void) => {
      fake.changed = handler;
      return () => {};
    },
  }),
}));

const { relay, resetRelay } = await import("$lib/relay.svelte");
const { attachedLine, attachedName, attachedWords, disconnect, followHosting, hosting, resetHosting, setKeepAwake, setOpen } =
  await import("$lib/hosting.svelte");

beforeEach(() => {
  resetHosting();
  resetRelay();
  fake.state = { open: false, keepAwake: false, heldAwake: false, attached: [] };
  fake.calls = [];
  fake.refuse = null;
});

describe("this machine as a host", () => {
  it("reads the state, and again each time the app says it changed", async () => {
    await followHosting();
    expect(hosting.open).toBe(false);
    fake.state = { open: true, keepAwake: true, heldAwake: true, attached: [{ device: "d-lab", sessions: 2, since: 0 }] };
    fake.changed!();
    await vi.waitFor(() => expect(hosting.attached).toHaveLength(1));
    expect(hosting.open).toBe(true);
    expect(hosting.heldAwake).toBe(true);
  });

  it("turns opening on and off, and keeps why a change failed", async () => {
    await setOpen(true);
    expect(hosting.open).toBe(true);
    expect(hosting.error).toBeNull();
    fake.refuse = "not signed in";
    await setOpen(false);
    expect(hosting.open).toBe(true);
    expect(hosting.error).toBe("not signed in");
    expect(hosting.changing).toBe(false);
    expect(fake.calls).toEqual(["open true", "open false"]);
  });

  it("keeps the machine awake and disconnects a machine attached", async () => {
    fake.state.attached = [{ device: "d-lab", sessions: 1, since: 0 }];
    await followHosting();
    await setKeepAwake(true);
    expect(hosting.keepAwake).toBe(true);
    await disconnect("d-lab");
    expect(hosting.attached).toEqual([]);
    expect(fake.calls).toEqual(["keep awake true", "disconnect d-lab"]);
  });
});

describe("what is said of the machines attached", () => {
  it("names each from the account's machines, or says how many", () => {
    relay.machines = [
      { device: "d-lab", machine: "m-lab", name: "lab", platform: "linux", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: 0 },
    ];
    expect(attachedWords()).toBeNull();
    hosting.attached = [{ device: "d-lab", sessions: 1, since: 0 }];
    expect(attachedWords()).toBe("lab is attached");
    expect(attachedLine(hosting.attached[0])).toBe("Linux · 1 session");
    hosting.attached.push({ device: "d-unknown", sessions: 3, since: 0 });
    expect(attachedName("d-unknown")).toBe("A machine of your account");
    expect(attachedLine(hosting.attached[1])).toBe("3 sessions");
    expect(attachedWords()).toBe("2 machines attached");
  });

  it("names a phone attached, and counts it apart", () => {
    const phone = { machine: null, state: "closed", choosable: false, chordVersion: "1.0.0", lastSeen: 0 } as const;
    relay.phones = [
      { ...phone, device: "d-pixel", name: "Pixel 9", platform: "android" },
      { ...phone, device: "d-ios", name: null, platform: "ios" },
    ];
    hosting.attached = [{ device: "d-pixel", sessions: 1, since: 0 }];
    expect(attachedWords()).toBe("Pixel 9 is attached");
    expect(attachedLine(hosting.attached[0])).toBe("Android · 1 session");
    expect(attachedName("d-ios")).toBe("A phone of your account");
    hosting.attached.push({ device: "d-lab", sessions: 1, since: 0 });
    expect(attachedWords()).toBe("1 machine and 1 phone attached");
  });

  it("says since when a machine is attached", () => {
    const since = new Date(2026, 11, 13, 14, 2).getTime() / 1000;
    const line = attachedLine({ device: "d-x", sessions: 1, since });
    expect(line.startsWith("Since ")).toBe(true);
    expect(line).toContain("02");
  });
});
