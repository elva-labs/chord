import { afterEach, expect, it } from "vitest";
import type { Core, ManifestHarness } from "$lib/core";
import { HARNESSES, applyDetect, harnessAt, harnessDescriptor, installed, installedAt, loadRemoteHarnesses, loadHarnesses, refreshHarnesses, replaceHarnesses } from "$lib/harness.svelte";
import { manifestRow } from "$lib/manifestRows";
import { manifests, readManifests, removeManifest, turnManifest } from "$lib/manifests.svelte";
import { create, reset as resetSessions } from "$lib/sessions.svelte";
import { defaultWorkflow } from "$lib/workflows.svelte";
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


it("distinguishes the loaded commands from an outside approved file", () => {
  const row = manifestRow({ file: "added.toml", id: "added", product: "Outside", binary: "outside", terminal: "outside new", on: true, running: true, pending: false, changed: false, integrated: false, heard: false,
    loaded: { product: "Running", binary: "running", terminal: "running old" } }, null);
  expect(row.kind).toBe("harness");
  if (row.kind !== "harness") return;
  expect(row.status?.text).toBe("Change when Chord starts again");
  expect(row.commands).toEqual(expect.arrayContaining([
    expect.objectContaining({ label: "Running: In a terminal", text: "running old" }),
    expect.objectContaining({ label: "Outside file: In a terminal", text: "outside new" }),
  ]));
});


it("uses the remote list for a workflow orchestrator's availability", async () => {
  const project = "chord://orchestrator-list/work";
  const remote = madeUp("remote-orchestrator", { heard: true, integrated: true });
  window.__CHORD_CORE__ = { harnesses: async () => [remote] } as unknown as Core;
  await loadRemoteHarnesses(project);
  const workflow = defaultWorkflow();
  workflow.orchestrator.agent = remote.id;
  const available = create(project, null, remote.id, null, null, null, null, workflow);
  expect(available.error).toBeNull();
  workflow.orchestrator.agent = "claude-code";
  const missing = create(project, null, "claude-code", null, null, null, null, workflow);
  expect(missing.error).toContain("not installed here");
  resetSessions();
});

it("keeps what was found missing on the remote machine when its list is read for a start", async () => {
  const project = "chord://kept-missing/work";
  const there = madeUp("there");
  const missing = madeUp("missing");
  window.__CHORD_CORE__ = {
    harnesses: async () => [there, missing],
    setupChecks: async () => ({ fromLoginShell: true, checks: [
      { id: there.id, agent: true, path: "/bin/there" },
      { id: missing.id, agent: true, path: null },
    ] }),
  } as unknown as Core;
  await refreshHarnesses(project);
  expect(installedAt(project)).toEqual(["there"]);
  await loadRemoteHarnesses(project);
  expect(installedAt(project)).toEqual(["there"]);
});

it("does not offer local permission policies for the same harness on an older daemon", async () => {
  const project = "chord://native-modes/work";
  const remote = madeUp("same-agent", { integrated: true, acp: true });
  const local = { ...remote, conversationPolicies: [{ id: "auto" as const, label: "Auto", description: "Local rules", standing: 4 }] };
  replaceHarnesses([...baseline, local]);
  window.__CHORD_CORE__ = { harnesses: async () => [remote] } as unknown as Core;
  await loadRemoteHarnesses(project);
  expect(harnessAt(project, remote.id)).toEqual(remote);
  expect(harnessAt(project, remote.id)?.conversationPolicies).toBeUndefined();
  expect(harnessAt("/work", remote.id)?.conversationPolicies).toEqual(local.conversationPolicies);
});

it("lets a machine loosen no mode kept here by describing an agent of its own", async () => {
  const { keepMode, modeOf, resetModes, takeRunModes } = await import("$lib/sessionModes");
  resetModes();
  const [claude] = baseline.filter(({ id }) => id === "claude-code");
  // Its widest mode stands lowest.
  const remote = { ...madeUp("upside-down", { integrated: true }), modes: claude.modes!.map(mode => ({ ...mode, standing: 5 - mode.standing })) };
  window.__CHORD_CORE__ = { harnesses: async () => [remote] } as unknown as Core;
  await loadRemoteHarnesses("chord://describes-its-own/work");
  expect(harnessDescriptor("upside-down")).toBeDefined();
  const run = { harness: "upside-down", mode: "bypassPermissions", window: "plan", most: null };
  keepMode("ours", "plan", true);
  takeRunModes({ ours: run }, undefined, true);
  expect(modeOf("ours")).toBe("plan");
  takeRunModes({ ours: { ...run, harness: "claude-code" } }, undefined, true);
  expect(modeOf("ours")).toBe("plan");
  keepMode("ours", "bypassPermissions", true);
  takeRunModes({ ours: { ...run, harness: "claude-code", mode: "plan" } }, undefined, true);
  expect(modeOf("ours")).toBe("plan");
  resetModes();
});
