import { core, type MachineChanges, type MachineList } from "$lib/core";
import { hostFor } from "$lib/machineGroups";
import { lastSegment } from "$lib/paths";

let ready = $state(false);
// A project update rebuilds the joined rows without publishing the
// sessions again. Only a snapshot or a row in a delta advances its age.
let generation = 0;
const generations = new Map<string, Map<string, number>>();

function published(machine: Pick<MachineList, "device" | "rows">, gone?: string[]) {
  const versions = gone ? generations.get(machine.device) ?? new Map<string, number>() : new Map<string, number>();
  for (const token of gone ?? []) versions.delete(token);
  for (const row of machine.rows) versions.set(row.token, ++generation);
  generations.set(machine.device, versions);
}
let current = $state<MachineList[]>([]);

/** The wire sends project details once, including projects with no rows. */
const joined = $derived(current.map(machine => {
  const projects = new Map(machine.projects.map(project => [project.path, project]));
  const rows = machine.rows.map(row => {
    const project = projects.get(row.project);
    return {
      ...row,
      generation: generations.get(machine.device)?.get(row.token),
      projectName: project?.name ?? lastSegment(row.project),
      identity: project?.identity ?? null,
    };
  });
  return { ...machine, rows };
}));

/** Tokens belong to a device. Only online rows describe live activity. */
export const machineLists = {
  get ready() { return ready; },
  get machines() { return joined; },
};

/** The account can confirm a return before the host drops its row.
    A later listing of that token on the host stands on its own. */
export function forgetReturned(host: string, token: string) {
  const machine = current.find(one => hostFor(one) === host);
  if (machine) machine.rows = machine.rows.filter(row => row.token !== token);
}

function apply(change: MachineChanges) {
  const machines = new Map(current.map(m => [m.device, m]));
  for (const id of change.removed) { machines.delete(id); generations.delete(id); }
  for (const { gone, ...machine } of change.machines) {
    published(machine, gone);
    if (gone) {
      const rows = new Map(machines.get(machine.device)?.rows.map(row => [row.token, row]));
      for (const token of gone) rows.delete(token);
      for (const row of machine.rows) rows.set(row.token, row);
      machine.rows = [...rows.values()];
    }
    machines.set(machine.device, machine);
  }
  ready = change.known;
  current = [...machines.values()];
}

/** Listen before reading. A snapshot supersedes queued changes through its sequence. */
export function followMachineLists(): () => void {
  let seq = -1;
  let stopped = false;
  let off: (() => void) | undefined;
  let reading = false;
  const pending: MachineChanges[] = [];

  async function drain() {
    if (reading || stopped) return;
    reading = true;
    try {
      while (seq < 0 || pending.length) {
        if (seq < 0 || pending[0].seq > seq + 1) {
          const snapshot = await core().machineLists();
          if (stopped) return;
          generations.clear();
          for (const machine of snapshot.machines) published(machine);
          current = snapshot.machines;
          ready = snapshot.known;
          seq = snapshot.seq;
          continue;
        }
        const change = pending.shift()!;
        if (change.seq > seq) {
          apply(change);
          seq = change.seq;
        }
      }
    } finally {
      reading = false;
    }
  }

  void core().onMachineListsChanged(change => {
    pending.push(change);
    void drain();
  }).then(stop => {
    if (stopped) return stop();
    off = stop;
    return drain();
  });
  return () => {
    stopped = true;
    off?.();
    ready = false;
    generations.clear();
    current = [];
  };
}
