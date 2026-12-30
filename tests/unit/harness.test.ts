import { beforeEach, describe, expect, it } from "vitest";
import {
  harnesses,
  applyDetect,
  detectFailed,
  installed,
  listedInSettings,
  isInstalled,
  isReady,
  resetHarnesses,
  unavailableReason,
  whereLooked,
} from "$lib/harness.svelte";

const claude = {
  id: "claude-code",
  path: "/usr/local/bin/claude",
  caps: null,
  fromLoginShell: true,
};
const codex = { id: "codex", path: "/usr/local/bin/codex", caps: null, fromLoginShell: true };
const noClaude = { ...claude, path: null };
const noCodex = { ...codex, path: null };
const noAntigravity = { id: "antigravity", path: null, caps: null, fromLoginShell: true };

beforeEach(resetHarnesses);

describe("detection", () => {
  it("is ready once one binary is found", () => {
    applyDetect(claude, true);
    expect(harnesses.availability).toBe("ready");
    expect(harnesses.paths["claude-code"]).toBe("/usr/local/bin/claude");
    expect(isReady()).toBe(true);
    expect(unavailableReason()).toBeNull();
  });

  it("offers the agents that are installed, in a fixed order", () => {
    applyDetect(codex, true);
    expect(installed()).toEqual(["codex"]);
    applyDetect(claude, true);
    expect(installed()).toEqual(["claude-code", "codex"]);
    expect(isInstalled("codex")).toBe(true);
    applyDetect(noCodex, true);
    expect(installed()).toEqual(["claude-code"]);
    expect(isInstalled("codex")).toBe(false);
  });

  // One missing binary is not the answer: the other may still be there.
  it("keeps looking until every agent has been asked for", () => {
    applyDetect(noClaude, true);
    expect(harnesses.availability).toBe("unknown");
    expect(unavailableReason()).toContain("Looking for");
    applyDetect(noCodex, true);
    expect(harnesses.availability).toBe("unknown");
    applyDetect(noAntigravity, true);
    expect(harnesses.availability).toBe("missing");
    expect(isReady()).toBe(false);
  });

  it("says so when there is no core behind the window", () => {
    applyDetect(noClaude, false);
    expect(harnesses.availability).toBe("detached");
    expect(unavailableReason()).toContain("Not connected");
  });

  // The distinction that turns a shrug into a next step.
  it("qualifies missing binaries when the login shell could not be read", () => {
    applyDetect({ ...noClaude, fromLoginShell: false }, true);
    applyDetect({ ...noCodex, fromLoginShell: false }, true);
    applyDetect({ ...noAntigravity, fromLoginShell: false }, true);
    expect(unavailableReason()).toContain("login shell could not be read");
  });

  it("lists in the settings, where none is found, only the harnesses that also run integrated", () => {
    applyDetect(noClaude, true);
    applyDetect(noCodex, true);
    applyDetect(noAntigravity, true);
    expect(listedInSettings()).toEqual(["claude-code", "codex", "antigravity"]);
    applyDetect({ ...noAntigravity, path: "/opt/homebrew/bin/agy" }, true);
    expect(listedInSettings()).toEqual(["antigravity"]);
  });

  it("names every agent when none is there", () => {
    applyDetect(noClaude, true);
    applyDetect(noCodex, true);
    applyDetect(noAntigravity, true);
    expect(unavailableReason()).toContain("None of claude, codex or agy was found on your PATH");
    expect(unavailableReason()).not.toContain("could not be read");
  });

  it("says where it looked, and what makes that unsure", () => {
    applyDetect({ ...noClaude, fromLoginShell: false }, true);
    applyDetect({ ...noCodex, fromLoginShell: false }, true);
    applyDetect({ ...noAntigravity, fromLoginShell: false }, true);
    expect(whereLooked()).toBe(
      "Chord looked for claude, codex and agy and found none, but your login shell could not be read, so the PATH searched may be incomplete.",
    );
    applyDetect(noClaude, true);
    expect(whereLooked()).toBe(
      "Chord looked for claude, codex and agy on the PATH that your login shell sets up, and found none.",
    );
    detectFailed("the core went away");
    expect(whereLooked()).toBe("the core went away");
  });

  it("reports the error when the lookup itself failed", () => {
    detectFailed("the core went away");
    expect(harnesses.availability).toBe("missing");
    expect(unavailableReason()).toBe("the core went away");
  });

  it("does not let one failed lookup hide an agent that was found", () => {
    applyDetect(claude, true);
    detectFailed("codex lookup failed");
    expect(harnesses.availability).toBe("ready");
  });

  it("clears a previous error on a fresh look", () => {
    detectFailed("transient");
    applyDetect(claude, true);
    expect(harnesses.error).toBeNull();
    expect(unavailableReason()).toBeNull();
  });

  it("says it is still looking before anything has been asked", () => {
    expect(unavailableReason()).toContain("Looking for");
  });
});
