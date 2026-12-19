import { expect, it, vi } from "vitest";
const calls = vi.hoisted(() => [] as unknown[]);
const gate = vi.hoisted(() => ({ release: () => {} }));
vi.mock("$lib/sessions.svelte", () => ({ loadHistories: (projects: string[]) => {
  calls.push(["history", projects]);
  return new Promise<void>((resolve) => { gate.release = resolve; });
} }));
vi.mock("$lib/sessionStore", () => ({ refreshSessionStore: async (project: string) => { calls.push(["store", project]); } }));
import { prepareReopen } from "$lib/reopenHistory";

it("waits for recovery before reading one authoritative store snapshot per machine", async () => {
  calls.length = 0;
  const ready = prepareReopen(["/one", "/two", "chord://lab/three", "/one"]);
  expect(calls).toEqual([["history", ["/one", "/two", "chord://lab/three"]]]);
  gate.release();
  await ready;
  expect(calls.slice(1)).toEqual([["store", "/two"], ["store", "chord://lab/three"]]);
});
