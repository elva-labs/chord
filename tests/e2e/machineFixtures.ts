import type { Page } from "@playwright/test";
import type { MachineList, SessionHereRow } from "../../src/lib/core";

export async function listMachines(page: Page, rows: Record<string, unknown>[], identity: { remote: string; subpath?: string | null }, name = "chord") {
  await page.waitForFunction(() => "__setMachineLists" in window);
  await page.evaluate(({rows, identity, name}) => {
    const relay = JSON.parse(localStorage.getItem("fake.relay") ?? '{"machines":[]}');
    const w = window as unknown as { __heldRows?: SessionHereRow[]; __setMachineLists(m: MachineList[]): void };
    const machines = new Map<string, MachineList>();
    for (const one of rows as Array<{machineId:string; machine:string; token:string; title:string; harness:string; started:number; lastTurn:number; turn:string}>) {
      const host = relay.machines?.find((m: MachineList) => m.machine === one.machineId);
      const held = w.__heldRows?.find(row => row.token === one.token);
      const path = held?.project.replace(/^chord:\/\/[^/]+/, "") ?? "/" + name;
      const machine: MachineList = machines.get(one.machineId) ?? {
        device: host?.device ?? one.machineId, machine: one.machineId, name: one.machine,
        state: host?.looking ? "online" : host?.state ?? "offline", platform: "linux", lastSeen: host?.lastSeen ?? 0,
        projects: [], rows: [],
      };
      if (!machine.projects.some(p => p.path === path))
        machine.projects.push({ path, name, identity: { ...identity }, inactive: false });
      machine.rows.push({
        token: one.token, project: path, title: one.title, harness: one.harness, conversation: held?.conversation ?? null,
        harnessAccount: held?.harnessAccount ?? null, started: one.started, lastTurn: one.lastTurn, running: one.turn === "running",
        cwd: held?.cwd?.replace(/^chord:\/\/[^/]+/, "") ?? null, run: held?.run ?? null, model: null, unread: false, terminal: held?.terminal ?? false, waits: null, profile: null,
      });
      machines.set(one.machineId, machine);
    }
    w.__setMachineLists([...machines.values()]);
  }, {rows,identity,name});
  await page.getByTestId("machine-chip").filter({ hasText: "All" }).click();
}

export async function projectPicker(page: Page) {
  // Exercise the picker directly, including states where no machine can be selected.
  await page.getByTestId("status-bar").waitFor();
  await page.evaluate(async () => {
    const { openRemote } = await import("/src/lib/remote.svelte.ts" as string);
    openRemote();
  });
}
