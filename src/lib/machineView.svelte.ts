import { getCurrentWindow } from "@tauri-apps/api/window";
import { core, type ElsewhereSession, type MachineList } from "$lib/core";
import { machineLists } from "$lib/machineLists.svelte";
import { ALL, HERE, hostFor, machineStatus, type Listed } from "$lib/machineGroups";
import { chordAccount } from "$lib/chordAccount.svelte";
import { focusPane } from "$lib/layout.svelte";
import { goTo, workspace } from "$lib/workspace.svelte";
import { takeFromEarlier } from "$lib/earlier.svelte";
import { isLive, sessions } from "$lib/sessions.svelte";
import { elsewhere, showElsewhere } from "$lib/elsewhere.svelte";
import { hostOf } from "$lib/remotePath";
import { apart } from "$lib/relay.svelte";

function storageKey() {
  try { return "chord.machine." + getCurrentWindow().label; }
  catch { return "chord.machine.main"; }
}

function restored() {
  try { return localStorage.getItem(storageKey()) ?? HERE; }
  catch { return HERE; }
}

let pending = $state.raw<Listed | null>(null);

export function cancelOpening() {
  pending = null;
}

export function finishOpening(item: Listed, machines: MachineList[]) {
  const machine = machines.find(m => m.device === item.machine.device);
  if (machine?.state === "connecting") return;
  cancelOpening();
  if (!machine) {
    workspace.error = "This machine is no longer in the account.";
    return;
  }
  if (unavailable(machine)) return;
  const row = machine.rows.find(r => r.token === item.row.token);
  if (row) openListed({ ...item, machine, row });
  else workspace.error = "This session is no longer on " + machineLabel(machine) + ".";
}

let chosen = $state(restored());
const selected = $derived(machineLists.ready ? machineLists.machines.find(m => m.device === chosen) : undefined);
export const machineView = {
  get pick() { return selected?.device ?? (chosen === ALL && machineLists.ready && machineLists.machines.length ? ALL : HERE); },
  get pending() { return pending; },
  get selected() { return selected; },
  get removed() { return machineLists.ready && chosen !== this.pick; },
};

export function pickMachine(device: string) {
  cancelOpening();
  chosen = device;
  try { localStorage.setItem(storageKey(), device); }
  catch { /* The choice lasts for this window. */ }
}

export function revealMachine(path: string) {
  if (machineView.pick === ALL) return;
  const host = hostOf(path);
  pickMachine(machineLists.machines.find(machine => hostFor(machine) === host)?.device ??
    (host && machineLists.machines.length ? ALL : HERE));
}

export const machineLabel = (machine: MachineList) => machine.name ? apart(machine.name) : machine.platform || "Another computer";

export function unavailable(machine: MachineList) {
  if (machine.state === "online") return false;
  workspace.error = machine.state === "asleep" || machine.state === "offline"
    ? `${machineLabel(machine)} is ${machine.state}.`
    : machineStatus(machine, Date.now());
  return true;
}

export async function connect(machine: MachineList) {
  if (unavailable(machine)) return false;
  try {
    const opened = await core().relayOpen(machine.device);
    if (opened.host !== hostFor(machine)) throw new Error("The machine changed. Pick it again.");
    return true;
  } catch (error) {
    workspace.error = String(error).replace(/^Error: /, "");
    return false;
  }
}

export async function setRead(item: Listed, read: boolean) {
  if (!await connect(item.machine)) return;
  try {
    if (read) await core().sessionsHeldRead(item.path, item.row.token, item.row.lastTurn);
    else await core().sessionsHeldUnread(item.path, item.row.token);
  } catch (error) {
    workspace.error = String(error).replace(/^Error: /, "");
  }
}

const copies = $derived(new Map((chordAccount.overview.elsewhere ?? []).map(one => [JSON.stringify([one.machineId, one.token]), one])));
export function copyOf(item: Listed) {
  return copies.get(JSON.stringify([item.machine.machine, item.row.token]));
}

export function openListed(item: Listed, move = false) {
  const { machine, row, path } = item;
  cancelOpening();
  const live = sessions.all.find(session => session.project === path && session.token === row.token && isLive(session));
  if (live && !move) {
    takeFromEarlier(live);
    goTo(live.key);
    if (row.unread && machine.state === "online") void setRead(item, true);
  } else {
    if (!move && machine.state === "connecting") {
      pending = item;
      return;
    }
    if (!move && !copyOf(item) && unavailable(machine)) return;
    const one: ElsewhereSession = copyOf(item) ?? {
      token: row.token, title: row.title, project: "", harness: row.harness, conversation: row.conversation,
      harnessAccount: row.harnessAccount, started: row.started, lastTurn: row.lastTurn,
      machine: machine.name, machineId: machine.machine ?? "", turn: row.running ? "running" : "idle",
      turnAt: null, work: null, workAt: null, worktree: null, notes: { brief: null, notes: [], items: [] },
    };
    elsewhere.listed = { session: one, project: path };
    showElsewhere(row.token, move ? "still" : "pick");
  }
  focusPane("agent");
}
