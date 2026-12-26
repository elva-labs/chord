import type { MachineList, MachineRow, ProjectInfo } from "$lib/core";
import { besideProject, CHORD, hostOf } from "./remotePath";
import { lastSegment } from "./paths";
import { sessionForest, type SessionTree } from "./sessionForest";

export const HERE = "here";
export const ALL = "all";
export const hostFor = (machine: MachineList) => CHORD + (machine.machine ?? machine.device);
export const needs = (row: MachineRow) => row.unread || row.waits != null;
export const running = (row: MachineRow) => row.run != null || row.running === true;
export const activeAt = (row: MachineRow) => row.lastTurn ?? row.started ?? 0;
export const rowId = (machine: MachineList, row: Pick<MachineRow, "token">) => "machine:" + JSON.stringify([machine.device, row.token]);

export interface Listed {
  id: string;
  path: string;
  machine: MachineList;
  row: MachineRow;
  children: Listed[];
}

export interface Group {
  project: ProjectInfo;
  paths: string[];
  rows: Listed[];
  used: number;
  active: boolean;
}

/** A window may already hold projects and runs from a watched machine.
    Keep each path once, even when it also comes in the host's list. */
export function machineGroups(
  pick: string, machines: MachineList[], open: ProjectInfo[],
  active: Set<string>, used: (path: string) => number | null,
  filed: Record<string, number> = {},
) {
  const groups = new Map<string, Group>();
  const byPath = new Map<string, Group>();
  const identities = new Map(machines.flatMap(machine => machine.projects.map(p =>
    [besideProject(hostFor(machine), p.path), p.identity] as const)));
  const selected = machines.find(m => m.device === pick);
  const includes = (host: string | null) => pick === ALL ||
    (selected ? host === hostFor(selected) : !host || !machines.some(machine => hostFor(machine) === host));
  function add(project: ProjectInfo, inUse: boolean) {
    const { path } = project;
    const identity = identities.has(path) ? identities.get(path) : project.identity;
    const key = pick === ALL && identity ? JSON.stringify([identity.remote, identity.subpath ?? null]) : path;
    let group = byPath.get(path) ?? groups.get(key);
    if (!group) {
      group = { project, paths: [], rows: [], used: 0, active: false };
      groups.set(key, group);
    }
    if (!byPath.has(path)) group.paths.push(path);
    byPath.set(path, group);
    group.active ||= inUse && (filed[path] === undefined || active.has(path));
    group.used = Math.max(group.used, used(path) ?? 0);
    return group;
  }
  for (const project of open) {
    if (includes(hostOf(project.path))) add(project, active.has(project.path));
  }
  const listed = new Map<string, Listed>();
  for (const machine of machines) {
    const host = hostFor(machine);
    if (!includes(host)) continue;
    const pathOf = (path: string) => besideProject(host, path);
    for (const project of machine.projects) {
      add({ ...project, path: pathOf(project.path), repository: null, isGit: true }, !project.inactive);
    }
    function entry(node: SessionTree<MachineRow>): Listed {
      const row = node.session;
      const item = { id: rowId(machine, row), machine, path: pathOf(row.project), row, children: node.children.map(entry) };
      listed.set(item.id, item);
      return item;
    }
    // A missing starter leaves only its live or waiting children on the list.
    for (const root of sessionForest(machine.rows)) {
      const row = root.session;
      if (row.starter != null && !root.starter && !running(row) && !needs(row) && !root.children.length) continue;
      const item = entry(root);
      const path = item.path;
      const group = byPath.get(path) ?? add({ path, name: lastSegment(path), isGit: true, repository: null }, !row.inactive);
      group.rows.push(item);
      group.active ||= needs(row) || !!row.running || (filed[path] !== undefined && activeAt(row) > filed[path]);
      group.used = Math.max(group.used, activeAt(row));
    }
  }
  return { groups: [...groups.values()], byPath, listed, includes };
}

export function machineStatus(machine: MachineList, now: number): string {
  const name = machine.name || "This machine";
  switch (machine.state) {
    case "online": return "";
    case "connecting": return "Connecting…";
    case "closed": return `On ${name}, turn on “Use this machine from my others” in Settings › Your machines.`;
    case "update": return `Update Chord on ${name}.`;
    case "app_update": return "Update Chord on this computer.";
    default: {
      const state = machine.state === "asleep" ? "Asleep" : "Offline";
      if (!machine.lastSeen) return state;
      const seen = new Date(machine.lastSeen * 1000);
      const time = seen.toDateString() === new Date(now).toDateString()
        ? seen.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hourCycle: "h23" })
        : seen.toLocaleDateString();
      return `${state} since ${time}`;
    }
  }
}
