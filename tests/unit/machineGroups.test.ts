import { expect, it } from "vitest";
import type { MachineList, MachineRow, ProjectInfo } from "$lib/core";
import { ALL, HERE, machineGroups, machineStatus, needs } from "$lib/machineGroups";

const identity = { remote: "example.org/team/map" };
const local: ProjectInfo = { name: "map", path: "/map", identity, repository: null, isGit: true };
const row = (token: string, project = "/work", extra: Partial<MachineRow> = {}): MachineRow => ({
  token, project, title: token, harness: "codex", conversation: token, harnessAccount: null,
  started: 1, lastTurn: 2, running: false, cwd: null, run: null, model: null, unread: false,
  terminal: false, waits: null, profile: null, ...extra,
});
const machine = (device: string): MachineList => ({
  device, machine: device, name: device, state: "online", platform: "linux", lastSeen: 0,
  projects: [
    { path: "/work", identity, name: "work", inactive: false },
    { path: "/empty", identity: null, name: "empty", inactive: true },
  ],
  rows: [row("same")],
});
const a = machine("a");
const b = machine("b");
const opened = { ...local, path: "chord://a/work" };
const groups = (pick: string, machines = [a,b]) =>
  machineGroups(pick, machines, [local, opened], new Set([local.path]), () => null);

it("merges Git checkouts only in All, keeping tokens and untracked folders per machine", () => {
  const view = groups(ALL);
  expect(view.groups).toHaveLength(3);
  expect(view.listed.size).toBe(2);
  expect(view.groups[0].paths).toEqual(["/map", "chord://a/work", "chord://b/work"]);
  expect(view.groups[0].rows.map(item => item.machine.device)).toEqual(["a","b"]);
  expect(view.groups.slice(1).every(group => !group.active)).toBe(true);
  expect(groups(HERE).groups.map(group => group.project.path)).toEqual(["/map"]);
  expect(groups("a").groups[0].project).toBe(opened);
  expect(groups("a").groups[0].rows).toHaveLength(1);
});

it("distinguishes subpaths and keeps window projects without a watcher accessible", () => {
  const other = machine("b");
  other.projects[0].identity = { ...identity, subpath: "docs" };
  expect(groups(ALL, [a,other]).groups).toHaveLength(4);
  expect(groups(HERE, []).groups.map(group => group.project)).toEqual([local, opened]);
});

it("attaches children and omits quiet orphans while keeping requests", () => {
  const host = machine("a");
  host.rows.push(row("child", "/other", { starter: "same" }), row("quiet", "/other", { starter: "" }),
    row("asking", "/empty", { starter: "missing", waits: "permission" }));
  const view = groups("a", [host]);
  expect(view.listed.size).toBe(3);
  expect(view.groups[0].rows[0].children[0].row.token).toBe("child");
  expect(view.groups[1].active).toBe(true);
});

it("uses the watched identity even when the window still has an old checkout identity", () => {
  const host = machine("a");
  host.projects[0].identity = null;
  expect(groups(ALL, [host]).groups).toHaveLength(3);
  expect(groups(HERE, [b]).groups.map(group => group.project.path)).toEqual(["/map", opened.path]);
  expect(groups(ALL, [b]).byPath.has(opened.path)).toBe(true);
});

it("respects filing a remote project until the host reports fresh work", () => {
  const host = machine("a");
  const list = () => machineGroups("a", [host], [], new Set(), () => null, { [opened.path]: 5 });
  expect(list().groups[0].active).toBe(false);
  host.rows[0].lastTurn = 6;
  expect(list().groups[0].active).toBe(true);
});

it("keeps an unfamiliar request in reach even without its starter", () => {
  const host = machine("a");
  host.rows = [row("new", "/empty", { starter: "missing", waits: "unknown" })];
  const view = groups("a", [host]);
  expect(view.groups[1].active).toBe(true);
  expect(needs(view.groups[1].rows[0].row)).toBe(true);
});

it("says since when a machine sleeps in the system's form of the time", () => {
  const at = new Date(2026, 11, 23, 15, 5);
  const asleep: MachineList = { ...machine("a"), state: "asleep", lastSeen: at.getTime() / 1000 };
  const time = at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  expect(machineStatus(asleep, at.getTime() + 60_000)).toBe(`Asleep since ${time}`);
});
