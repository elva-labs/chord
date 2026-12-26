import type { Page } from "@playwright/test";
import type { MachineList, SessionHereRow } from "../../src/lib/core";

/** The same conversations as the copy and move fixtures, reported by
    their hosts on the independent list stream. */
export async function listCopies(page: Page) {
  await page.waitForFunction(() => "__setMachineLists" in window);
  await page.evaluate(async () => {
    const { chordAccount } = await import("/src/lib/chordAccount.svelte.ts" as string);
    const { relay } = await import("/src/lib/relay.svelte.ts" as string);
    const w = window as unknown as { __heldRows?: SessionHereRow[]; __setMachineLists(m: MachineList[]): void };
    const machines = new Map<string, MachineList>();
    for (const one of chordAccount.overview.elsewhere) {
      const project = chordAccount.overview.projects.find((p: { id: string }) => p.id === one.project);
      const host = relay.machines.find((m: MachineList) => m.machine === one.machineId);
      const held = w.__heldRows?.find(row => row.token === one.token);
      const path = held?.project.replace(/^chord:\/\/[^/]+/, "") ?? "/" + project.name;
      const machine: MachineList = machines.get(one.machineId) ?? {
        device: host?.device ?? one.machineId, machine: one.machineId, name: one.machine,
        state: host?.state ?? "offline", platform: "linux", lastSeen: host?.lastSeen ?? 0,
        projects: [], rows: [],
      };
      if (!machine.projects.some(p => p.path === path))
        machine.projects.push({ path, name: project.name, identity: { ...project.identity }, inactive: false });
      machine.rows.push({
        token: one.token, project: path, title: one.title, harness: one.harness, conversation: held?.conversation ?? null,
        harnessAccount: null, started: one.started, lastTurn: one.lastTurn, running: one.turn === "running",
        cwd: null, run: held?.run ?? null, model: null, unread: false, terminal: held?.terminal ?? false, waits: null, profile: null,
      });
      machines.set(one.machineId, machine);
    }
    w.__setMachineLists([...machines.values()]);
  });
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
