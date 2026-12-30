import { windowStorage } from "$lib/windowStorage";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { core, type ElsewhereSession, type MachineList } from "$lib/core";
import { machineLists } from "$lib/machineLists.svelte";
import { ALL, HERE, hostFor, machineStatus, type Listed } from "$lib/machineGroups";
import { chordAccount } from "$lib/chordAccount.svelte";
import { focusPane } from "$lib/layout.svelte";
import { goTo, workspace } from "$lib/workspace.svelte";
import { openingListed } from "$lib/putAway.svelte";
import { isLive, sessions } from "$lib/sessions.svelte";
import { elsewhere, showElsewhere } from "$lib/elsewhere.svelte";
import { CHORD, hostOf, pathOn } from "$lib/remotePath";
import { holderOf } from "$lib/rowHolding";
import { movedAwayOf, movedMachineId } from "$lib/movedAway.svelte";
import { apart, relay } from "$lib/relay.svelte";

function storageKey() {
  try { return "chord.machine." + getCurrentWindow().label; }
  catch { return "chord.machine.main"; }
}

function restored() {
  try { return windowStorage.getItem(storageKey()) ?? HERE; }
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
// A live attachment can precede the watch snapshot for its machine.
// Keep that snapshot intact so subsequent deltas apply to the right rows.
const withAttachments = $derived.by(() => {
  if (!chordAccount.overview.movedAway?.length) return null;
  const list: MachineList[] = [...machineLists.machines];
  let added = false;
  for (const session of sessions.all) {
    const held = session.fromMachineList;
    if (!held || !isLive(session)) continue;
    const move = movedAwayOf(session.token);
    if (!move || move.deleted || move.stage !== "done") continue;
    const id = movedMachineId(move);
    if (hostOf(session.project) !== CHORD + id) continue;
    const peer = relay.machines.find(m => m.machine === id);
    const index = list.findIndex(m => m.machine === id || m.device === peer?.device);
    let machine = list[index];
    if (machine?.machine !== id) {
      if (!peer) continue;
      machine = { ...peer, state: peer.state === "looking" ? "connecting" : peer.state, projects: [], rows: [] };
    }
    if (machine.rows.some(row => row.token === session.token)) continue;
    const row = { ...held, project: pathOn(session.project), unread: session.unread, lastLine: session.note ?? held.lastLine };
    added = true;
    list[index < 0 ? list.length : index] = { ...machine, rows: [...machine.rows, row] };
  }
  return added ? list : null;
});
const machines = $derived(withAttachments ?? machineLists.machines);
const ready = $derived(machineLists.ready || withAttachments !== null);
const selected = $derived(ready ? machines.find(m => m.device === chosen) : undefined);
export const machineView = {
  get machines() { return machines; },
  get pick() { return selected?.device ?? (chosen === ALL && ready && machines.length ? ALL : HERE); },
  get pending() { return pending; },
  get selected() { return selected; },
  get removed() { return machineLists.ready && chosen !== this.pick; },
};

export function pickMachine(device: string) {
  cancelOpening();
  chosen = device;
  try { windowStorage.setItem(storageKey(), device); }
  catch { /* The choice lasts for this window. */ }
}

export function revealMachine(path: string) {
  if (machineView.pick === ALL) return;
  const host = hostOf(path);
  pickMachine(machines.find(machine => hostFor(machine) === host)?.device ??
    (host && machines.length ? ALL : HERE));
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

export async function setRead(item: Pick<Listed, "machine" | "row" | "path">, read: boolean) {
  if (!await connect(item.machine)) return;
  try {
    if (read) await core().sessionsHeldRead(item.path, item.row.token, item.row.lastTurn);
    else await core().sessionsHeldUnread(item.path, item.row.token);
  } catch (error) {
    workspace.error = String(error).replace(/^Error: /, "");
  }
}

export function openListed(item: Listed, move = false) {
  const { machine, row, path } = item;
  cancelOpening();
  if (!move) openingListed(item);
  const live = holderOf({ ...row, project: path, from: row.briefingFrom, byHand: row.detached }, isLive);
  if (live && !move) {
    goTo(live.key);
    if (row.unread && machine.state === "online") void setRead(item, true);
  } else {
    if (!move && machine.state === "connecting") {
      pending = item;
      return;
    }
    if (!move && unavailable(machine)) return;
    const one: ElsewhereSession = {
      token: row.token, title: row.title, project: "", harness: row.harness, conversation: row.conversation,
      harnessAccount: row.harnessAccount, started: row.started, lastTurn: row.lastTurn,
      machine: machine.name, machineId: machine.machine ?? "", turn: row.running ? "running" : "idle",

    };
    elsewhere.listed = { session: one, project: path };
    showElsewhere(row.token, move ? "still" : "pick");
  }
  focusPane("agent");
}
