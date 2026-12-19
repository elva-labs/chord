import { afterEach, expect, it } from "vitest";
import type { Core, ManifestHarness } from "$lib/core";
import { HARNESSES, applyDetect, harnessDescriptor, installed, installedAt, loadHarnesses, refreshHarnesses, replaceHarnesses } from "$lib/harness.svelte";
import { manifestRow } from "$lib/manifestRows";
import { manifests, readManifests, removeManifest, turnManifest } from "$lib/manifests.svelte";
import { fakeIntegrated } from "../fakeIntegrated";
import { madeUp } from "../madeUpHarness";

const baseline = fakeIntegrated().harnesses();
const previous = window.__CHORD_CORE__;
afterEach(() => {
  window.__CHORD_CORE__ = previous;
  replaceHarnesses(baseline);
});

it("replaces descriptions and drops idle removed harnesses while keeping an offered running harness", () => {
  const active = madeUp("active");
  const idle = madeUp("idle");
  replaceHarnesses([...baseline, active, idle]);
  applyDetect({ id: "idle", path: "/bin/idle", fromLoginShell: true, caps: idle.caps }, true);
  replaceHarnesses([...baseline, { ...active, product: "Current active" }]);
  expect(HARNESSES).toContain("active");
  expect(HARNESSES).not.toContain("idle");
  expect(installed()).not.toContain("idle");
  expect(harnessDescriptor("active")?.product).toBe("Current active");
});

it("offers an enabled manifest immediately while another harness remains available", async () => {
  const added = madeUp("added", { integrated: true, heard: true });
  let on = false;
  const row: ManifestHarness = {
    file: "added.toml", id: "added", product: "Added", binary: "added", hash: "aa",
    integrated: true, heard: true, on: false, changed: false, running: false,
    found: "/bin/added", error: null, pending: false,
  };
  window.__CHORD_CORE__ = {
    manifestHarnessSet: async () => { on = true; },
    manifestHarnesses: async () => [{ ...row, on, running: on }],
    harnesses: async () => on ? [...baseline, added] : baseline,
    detect: async (id: string) => ({ id, path: `/bin/${id}`, fromLoginShell: true }),
    setupChecks: async () => ({ checks: [], fromLoginShell: true }),
  } as unknown as Core;
  replaceHarnesses(baseline);
  await turnManifest("added.toml", true, "aa");
  expect(installed()).toContain("added");
  expect(HARNESSES).toContain(baseline[0].id);
  expect(manifests.list?.[0].running).toBe(true);
  on = false;
  window.__CHORD_CORE__.manifestHarnesses = async () => [{ ...row, error: "not valid TOML", pending: false }];
  // The core keeps its current descriptions when validation fails.
  window.__CHORD_CORE__.harnesses = async () => [...baseline, added];
  await readManifests();
  expect(HARNESSES).toContain("added");
  expect(manifests.list?.[0].error).toBe("not valid TOML");
  window.__CHORD_CORE__.manifestHarnesses = async () => [];
  window.__CHORD_CORE__.manifestHarnessRemove = async () => {};
  window.__CHORD_CORE__.harnesses = async () => baseline;
  await removeManifest("added.toml", "aa");
  expect(HARNESSES).not.toContain("added");
  expect(installed()).not.toContain("added");
});

it("explains a changed approved harness retained for a running session", () => {
  const row = manifestRow({ file: "added.toml", id: "added", product: "Added", binary: "added",
    on: true, running: true, pending: true, changed: false, integrated: true, heard: true,
    found: "/bin/added" }, null);
  expect(row.kind).toBe("harness");
  if (row.kind !== "harness") return;
  expect(row.status?.text).toBe("On when its sessions end");
  expect(row.say?.before).toContain("running session");
});


it("uses the remote daemon's current catalog without replacing the local list", async () => {
  const remote = madeUp("remote-added", { integrated: true, heard: true });
  const asked: (string | undefined)[] = [];
  window.__CHORD_CORE__ = {
    harnesses: async (path?: string) => { asked.push(path); return [remote]; },
    setupChecks: async (_fresh?: boolean, path?: string) => {
      asked.push(path);
      return { fromLoginShell: true, checks: [{ id: remote.id, agent: true, path: "/bin/remote" }] };
    },
  } as unknown as Core;
  replaceHarnesses(baseline);
  applyDetect({ id: baseline[0].id, path: "/bin/local", fromLoginShell: true, caps: null }, true);
  await refreshHarnesses("chord://reload-machine/work");
  expect(asked).toEqual(["chord://reload-machine/work", "chord://reload-machine/work"]);
  expect(installedAt("chord://reload-machine/elsewhere")).toEqual(["remote-added"]);
  expect(installedAt("/local")).toContain(baseline[0].id);
  expect(HARNESSES).not.toContain("remote-added");
  expect(harnessDescriptor("remote-added")?.id).toBe("remote-added");
});


it("keeps a newer catalog when an earlier read finishes later", async () => {
  const added = madeUp("newest");
  let first!: (list: typeof baseline) => void;
  let second!: (list: typeof baseline) => void;
  let calls = 0;
  window.__CHORD_CORE__ = {
    harnesses: () => new Promise(resolve => { if (calls++ === 0) first = resolve; else second = resolve; }),
  } as unknown as Core;
  const older = loadHarnesses();
  const newer = loadHarnesses();
  second([...baseline, added]);
  await newer;
  first(baseline);
  await older;
  expect(HARNESSES).toContain("newest");
});
