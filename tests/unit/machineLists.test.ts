import { expect, it, vi } from "vitest";
import type { MachineChanges, MachineList, MachineLists, MachineRow } from "$lib/core";

let send: (change: MachineChanges) => void;
let answer: (snapshot: MachineLists) => void;
const off = vi.fn();
vi.mock("$lib/core", () => ({
  core: () => ({
    onMachineListsChanged: async (handler: typeof send) => { send = handler; return off; },
    machineLists: () => new Promise<MachineLists>(resolve => { answer = resolve; }),
  }),
}));
const { followMachineLists, forgetReturned, machineLists } = await import("$lib/machineLists.svelte");

function machine(device: string): MachineList {
  return {
    device, machine: device, state: "online", name: device, platform: "linux", lastSeen: 5,
    projects: [{ path: "/empty", name: "empty", inactive: true, identity: null }],
    rows: [{ token: "same", project: "/work", unread: true } as MachineRow],
  };
}

it("merges changes during a read by device, replaces stale rows and forgets removed computers", async () => {
  const stop = followMachineLists();
  await vi.waitFor(() => expect(answer).toBeDefined());
  const a = machine("a"), b = machine("b");
  send({ known: true, seq: 1, machines: [], removed: ["a"] });
  send({ known: true, seq: 2, machines: [{ ...a, gone: ["same"], rows: [] }], removed: [] });
  answer({ known: true, seq: 1, machines: [a, b] });
  await vi.waitFor(() => expect(machineLists.machines.map(m => m.rows.length)).toEqual([0, 1]));
  expect(machineLists.machines[0].projects[0].path).toBe("/empty");
  send({ known: true, seq: 3, machines: [{ ...b, state: "closed", projects: [], rows: [] }], removed: ["a"] });
  expect(machineLists.machines).toMatchObject([{ device: "b", state: "closed", rows: [] }]);
  stop();
  expect(off).toHaveBeenCalledOnce();
  expect(machineLists.machines).toEqual([]);
});

it("drops a returned session only from its former host until that host lists it again", async () => {
  const prior = answer;
  const stop = followMachineLists();
  await vi.waitFor(() => expect(answer).not.toBe(prior));
  const a = machine("a"), b = machine("b");
  answer({ known: true, seq: 1, machines: [a, b] });
  await vi.waitFor(() => expect(machineLists.machines).toHaveLength(2));
  forgetReturned("chord://a", "same");
  expect(machineLists.machines.map(m => m.rows.length)).toEqual([0, 1]);
  send({ known: true, seq: 2, machines: [{ ...machine("a"), gone: [] }], removed: [] });
  expect(machineLists.machines.map(m => m.rows.length)).toEqual([1, 1]);
  stop();
});

it("joins project names and git identities to unchanged rows", async () => {
  const prior = answer;
  const stop = followMachineLists();
  await vi.waitFor(() => expect(answer).not.toBe(prior));
  const a = machine("a");
  answer({ known: true, seq: 1, machines: [a] });
  await vi.waitFor(() => expect(machineLists.machines[0]?.rows[0].projectName).toBe("work"));
  const identity = { remote: "example.org/team/project", subpath: null };
  send({
    known: true, seq: 2, removed: [],
    machines: [{
      ...a, rows: [], gone: [],
      projects: [{ path: "/work", name: "shared", identity, inactive: false }],
    }],
  });
  expect(machineLists.machines[0].rows[0]).toMatchObject({ projectName: "shared", identity });
  stop();
});
