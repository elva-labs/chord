import { afterEach, expect, it } from "vitest";
import type { MachineList } from "$lib/core";
import { canPick, option } from "$lib/startMachine.svelte";
import { cancelPreparation, matchesProject, preparations } from "$lib/sessionProject.svelte";
import { create, reset } from "$lib/sessions.svelte";
import { linkFor } from "$lib/integrated.svelte";
import { workspace } from "$lib/workspace.svelte";

const identity = { remote: "github.com/example/harbor-map", subpath: "tools" };
const machine: MachineList = { name: "Juniper", platform: "linux", state: "online", machine: "juniper", device: "j",
  lastSeen: 0, projects: [], rows: [] };

afterEach(() => {
  workspace.open = [];
  reset();
});

it("matches the subfolder as well as the git remote", () => {
  expect(matchesProject(identity, { ...identity })).toBe(true);
  expect(matchesProject(identity, { remote: identity.remote })).toBe(false);
  expect(matchesProject({ remote: identity.remote, subpath: null }, { remote: identity.remote })).toBe(true);
});

it("offers only a fresh standalone conversation and explains unavailable destinations", () => {
  const path = "/work/tools";
  workspace.open = [{ path, name: "tools", repository: "/work", isGit: true, identity }];
  const row = create(path, null, "claude-code", null, null, null, null, null, "integrated");
  expect(canPick(row)).toBe(true);
  expect(option(row, machine).hint).toBe("Clones harbor-map there first");
  expect(option(row, { ...machine, state: "asleep" }).why).toContain("Asleep");
  expect(option(row, { ...machine, state: "update" }).why).toBe("Needs a newer Chord");
  workspace.open[0].identity = null;
  expect(option(row, machine).why).toContain("no git remote");
  row.team = "Crew";
  expect(canPick(row)).toBe(false);
  row.team = null;
  linkFor(row.key).conversation.apply({ type: "message", message: "one", text: "Hello", images: [], state: "sent", error: null });
  expect(canPick(row)).toBe(false);
});

it("a second cancel cannot reach a later job", () => {
  let cancelled = 0;
  preparations.test = {text: "Cloning", cancel: () => cancelled++};
  cancelPreparation("test");
  cancelPreparation("test");
  expect(cancelled).toBe(1);
  expect(preparations.test).toBeUndefined();
});

it("two starts share a clone and only the last cancellation stops it", async () => {
  const { shareCopy } = await import("$lib/sessionProject.svelte");
  const a = new AbortController();
  const b = new AbortController();
  let starts = 0;
  let stops = 0;
  const start = ({controller}: {controller: AbortController}) => {
    starts++;
    return new Promise<null>(resolve => controller.signal.addEventListener("abort", () => { stops++; resolve(null); }));
  };
  const first = shareCopy("repo", "a", a.signal, start);
  const second = shareCopy("repo", "b", b.signal, start);
  expect(starts).toBe(1);
  a.abort();
  expect(await first).toBeNull();
  expect(stops).toBe(0);
  b.abort();
  expect(await second).toBeNull();
  expect(stops).toBe(1);
});

it("both waiting sessions get the completed project", async () => {
  const {shareCopy} = await import("$lib/sessionProject.svelte");
  const start = async () => "/work/tools";
  const first = shareCopy("checkout", "a", new AbortController().signal, start);
  const second = shareCopy("checkout", "b", new AbortController().signal, async () => "wrong");
  expect(await Promise.all([first,second])).toEqual(["/work/tools","/work/tools"]);
});

it("after restart cleans up only the exact empty remote run", async () => {
  const { deferStop, retryStops } = await import("$lib/draftTransfer.svelte");
  const host = "chord://juniper";
  const stops: string[] = [];
  const w = window as unknown as {__CHORD_CORE__: unknown};
  const previous = w.__CHORD_CORE__;
  w.__CHORD_CORE__ = {
    relayOpen: async () => ({host}),
    sessionsHeld: async () => ({rows:[{token:"unused",run:"first"}, {token:"changed",run:"third"}]}),
    integratedStop: async (id:string) => stops.push(id),
  };
  try {
    deferStop(host + "/work","unused","first");
    deferStop(host + "/work","changed","second");
    await retryStops([{...machine,state:"asleep"}]);
    expect(stops).toEqual([]);
    await retryStops([machine]);
    expect(stops).toEqual(["first"]);
    expect(localStorage.getItem("chord.stopEmpty.unused")).toBeNull();
  } finally { w.__CHORD_CORE__ = previous; }
});
