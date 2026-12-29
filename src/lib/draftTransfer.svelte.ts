import { windowStorage } from "$lib/windowStorage";
import { core, type MachineList } from "$lib/core";
import { hostFor } from "$lib/machineGroups";
import { machineLists } from "$lib/machineLists.svelte";
import { hostOf } from "$lib/remotePath";
import { untrack } from "svelte";

export const startingThere = $state<Record<string, boolean>>({});
export const transfers = $state<Record<string, { name: string; send: boolean; abort: AbortController }>>({});

export function holdSend(key: string) {
  const change = transfers[key];
  if (!change) return false;
  change.send = true;
  return true;
}

export function cancelTransfer(key: string) {
  const change = transfers[key];
  delete transfers[key];
  change?.abort.abort();
}

/** Only an explicitly remembered empty conversation can be picked again after a reload. */
export function emptyDraft(token: string, value?: boolean) {
  const key = "chord.emptyDraft." + token;
  try {
    if (value === true) windowStorage.setItem(key, "1");
    if (value === false) windowStorage.removeItem(key);
    return windowStorage.getItem(key) === "1";
  } catch { return false; }
}

const prefix = "chord.stopEmpty.";
const retrying = new Set<string>();
export function deferStop(project: string, token: string, handle: string) {
  const host = hostOf(project);
  if (!host) return;
  const key = prefix + token;
  const record = JSON.stringify({ host, handle });
  windowStorage.setItem(key, record);
  return () => {
    if (windowStorage.getItem(key) === record) windowStorage.removeItem(key);
  };
}

/** A restarted machine may have a different run. Only stop the exact empty run left behind. */
export async function retryStops(machines: MachineList[]) {
  for (const key of windowStorage.keys(prefix)) {
    if (retrying.has(key)) continue;
    retrying.add(key);
    try {
      const { host, handle } = JSON.parse(windowStorage.getItem(key)!);
      const machine = machines.find(m => m.state === "online" && hostFor(m) === host);
      if (!machine || (await core().relayOpen(machine.device)).host !== host) continue;
      const { rows } = await core().sessionsHeld(host);
      const row = rows.find(r => r.token === key.slice(prefix.length));
      if (row && row.run === handle && !row.lastTurn) {
        if (row.running) continue;
        await core().integratedStop(handle);
      }
      windowStorage.removeItem(key);
    } catch { /* Retry when the machine answers again. */ }
    finally { retrying.delete(key); }
  }
}

export function followEmptyStops() {
  return $effect.root(() => {
    const retry = () => void retryStops(machineLists.machines);
    $effect(() => {
      machineLists.machines;
      untrack(retry);
    });
    const timer = setInterval(retry, 30_000);
    return () => clearInterval(timer);
  });
}
