import { describe, expect, it } from "vitest";
import type { HarnessDescriptor, HarnessId, HarnessMode } from "$lib/core";
import {
  HARNESSES,
  applyDetect,
  capsOf,
  describeHarnesses,
  forgetHarnesses,
  harnessDescriptor,
  harnessLabel,
  harnessName,
  harnessProfile,
  harnessTag,
  heardHarnesses,
  installed,
  isHarness,
  unheardReason,
} from "$lib/harness.svelte";
import { modelFromKey, offeredHarnesses } from "$lib/models";
import { readWorkflow } from "$lib/workflows.svelte";
import { carriedOver, fitMode, modeName, narrowerOf, nextNarrower } from "$lib/modeFit";
import { adoptLastChosen, asksFirst, chosenFor, lastChosenSettings, resetLastChosen } from "$lib/lastChosen.svelte";
import { fakeIntegrated } from "../fakeIntegrated";
import described from "../fixtures/harnesses.json";
import { NO_CAPS, madeUp } from "../madeUpHarness";

// A harness the window has never heard of, as the core might describe it.
const gemini = {
  id: "gemini",
  product: "Gemini CLI",
  name: "Gemini",
  binary: "gemini",
  dirVar: "GEMINI_CLI_HOME",
  defaultDir: ".gemini",
  setup: { command: null, link: "https://example.test/install", oldest: null },
  signIn: {
    terminal: "gemini",
    browser: [],
    status: [],
    oneAtATime: false,
    hint: "{product} is not signed in on this account.",
    noPlan: "This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has {product} with no login; sign in with /login to see a plan's.",
    page: "a sign-in page",
    setupCommand: "gemini",
    setupHint: "Run it once in a terminal and sign in.",
  },
  caps: { ...NO_CAPS, resumable: true, acp: true },
  modes: [
    mode("default", "Default", 1, { kept: true, asksFirst: true }),
    mode("auto_edit", "Auto edit", 2, { kept: true }),
    mode("plan", "Plan", 0),
    mode("yolo", "YOLO", 5, { startable: false }),
  ],
} satisfies HarnessDescriptor;

function mode(id: string, label: string, standing: number, more: Partial<HarnessMode> = {}): HarnessMode {
  return {
    id,
    label,
    description: null,
    standing,
    startable: true,
    kept: false,
    asksFirst: false,
    storedAs: null,
    ...more,
  };
}

// Tests in a file run in order. The second adds to the module's list, which
// the first reads as it was set up.
describe("the harnesses the core describes", () => {
  it("are the three the core drives, named as it names them", () => {
    expect(HARNESSES).toEqual(["claude-code", "codex", "antigravity"]);
    expect(harnessLabel("claude-code")).toBe("Claude Code");
    expect(harnessName("claude-code")).toBe("Claude");
    expect(harnessLabel("codex")).toBe("Codex");
    expect(harnessTag("claude-code")).toBe("claude");
    expect(harnessTag("codex")).toBe("codex");
    expect(harnessProfile("claude-code").configVar).toBe("CLAUDE_CONFIG_DIR");
    expect(harnessProfile("codex").configVar).toBe("CODEX_HOME");
    expect(harnessLabel("antigravity")).toBe("Antigravity CLI");
    expect(harnessTag("antigravity")).toBe("antigravity");
    // Nothing but the home moves its folder.
    expect(harnessProfile("antigravity").configVar).toBe("");
    expect(isHarness("claude-code")).toBe(true);
    expect(isHarness("gemini")).toBe(false);
    expect(isHarness(7)).toBe(false);
    for (const id of ["constructor", "toString", "__proto__"]) expect(isHarness(id)).toBe(false);
  });

  it("are what the fake core answers with, as the core's own test has them", () => {
    expect(fakeIntegrated().harnesses()).toEqual(described);
  });

  it("take a harness only the core knows into every list and label", () => {
    expect(modelFromKey("gemini:flash")).toBeNull();
    // Its modes are not known: none is fitted, kept or named.
    expect(fitMode("claude-code", "auto", gemini.id)).toBeNull();
    expect(fitMode(gemini.id, "auto_edit", "claude-code")).toBeNull();
    expect(nextNarrower(gemini.id, "auto_edit")).toBeNull();
    expect(carriedOver(gemini.id, "default")).toBe(false);
    expect(asksFirst(gemini.id, "default")).toBe(false);
    expect(modeName(gemini.id, "auto_edit")).toBe("auto_edit");
    expect(() => readWorkflow({ name: "W", orchestrator: { agent: "gemini", model: "flash" }, steps: [] })).toThrow(
      "names a harness that is one of claude-code, codex, antigravity.",
    );

    describeHarnesses([gemini]);
    // Described again, as a second core would, it is not listed twice.
    describeHarnesses([gemini]);

    expect(HARNESSES).toEqual(["claude-code", "codex", "antigravity", "gemini"]);
    expect(isHarness("gemini")).toBe(true);
    expect(harnessLabel(gemini.id)).toBe("Gemini CLI");
    expect(harnessName(gemini.id)).toBe("Gemini");
    expect(harnessTag(gemini.id)).toBe("gemini");
    expect(offeredHarnesses([], [])).toEqual(["claude-code", "codex", "antigravity", "gemini"]);
    expect(modelFromKey("gemini:flash")).toEqual({ agent: "gemini", model: "flash" });

    applyDetect({ id: "claude-code", path: "/usr/local/bin/claude", caps: null, fromLoginShell: true }, true);
    expect(installed()).toEqual(["claude-code"]);
  });

  it("leave a harness whose turns are not heard out of every workflow", () => {
    expect(heardHarnesses()).toEqual(["claude-code", "codex", "antigravity"]);
    const reason =
      "Chord cannot hear when a turn of Gemini CLI ends and gives it none of its tools, so no session can start it or wait on it, and a workflow cannot name it. Choose Claude Code, Codex or Antigravity CLI.";
    expect(unheardReason(gemini.id)).toBe(reason);
    expect(() => readWorkflow({ name: "W", orchestrator: { agent: "gemini", model: "flash" }, steps: [] })).toThrow(
      `The orchestrator names Gemini CLI. ${reason}`,
    );
    expect(() =>
      readWorkflow({
        name: "W",
        orchestrator: { agent: "claude-code", model: "opus" },
        steps: [{ kind: "work", name: "Work", models: [{ agent: "gemini", model: "flash" }], parallel: 1 }],
      }),
    ).toThrow(`Step 1 names Gemini CLI. ${reason}`);
    expect(() =>
      readWorkflow({
        name: "W",
        orchestrator: { agent: "codex", model: "default" },
        steps: [{ kind: "work", name: "Work", models: [], parallel: 1 }],
      }),
    ).not.toThrow();
  });

  it("offer, fit and keep a harness's modes as the core describes them", () => {
    expect(modeName(gemini.id, "auto_edit")).toBe("Auto edit");
    expect(modeName(gemini.id, "yolo")).toBe("YOLO");
    // Started from another harness: the widest that goes no further.
    expect(fitMode("claude-code", "acceptEdits", gemini.id)).toBe("auto_edit");
    expect(fitMode("claude-code", "auto", gemini.id)).toBe("auto_edit");
    expect(fitMode("claude-code", "default", gemini.id)).toBe("default");
    expect(fitMode("claude-code", "plan", gemini.id)).toBe("plan");
    expect(fitMode(gemini.id, "auto_edit", "codex")).toBe("read-only");
    expect(fitMode(gemini.id, "yolo", "claude-code")).toBe("auto");
    // A mode no session starts in gives the nearest below it.
    expect(fitMode(gemini.id, "yolo", gemini.id)).toBe("auto_edit");
    expect(fitMode(gemini.id, "plan", gemini.id)).toBe("plan");
    expect(nextNarrower(gemini.id, "auto_edit")).toBe("default");
    expect(narrowerOf(gemini.id, "auto_edit", "plan")).toBe("plan");
    expect(asksFirst(gemini.id, "default")).toBe(true);

    expect(carriedOver(gemini.id, "auto_edit")).toBe(true);
    expect(carriedOver(gemini.id, "plan")).toBe(false);
    expect(carriedOver(gemini.id, "yolo")).toBe(false);
    adoptLastChosen({ [gemini.id]: { mode: "auto_edit", model: "flash" } });
    expect(chosenFor(gemini.id)).toEqual({ mode: "auto_edit", model: "flash" });
    expect(lastChosenSettings().lastChosen?.[gemini.id]).toEqual({ mode: "auto_edit", model: "flash" });
    adoptLastChosen({ [gemini.id]: { mode: "yolo", model: "flash" } });
    expect(chosenFor(gemini.id)).toEqual({ model: "flash" });
    resetLastChosen();
  });

  it("registers and reads prototype-named harness ids without hitting Object.prototype", () => {
    const ids = ["constructor", "toString", "__proto__"];
    try {
      for (const id of ids) {
        expect(isHarness(id)).toBe(false);
        expect(harnessDescriptor(id)).toBeUndefined();
        expect(harnessLabel(id)).toBe(id);
        expect(harnessName(id)).toBe(id);
      }
      describeHarnesses(ids.map((id) => madeUp(id, { resumable: true })));
      // Describing them again does not duplicate entries.
      describeHarnesses(ids.map((id) => madeUp(id, { resumable: false })));
      for (const id of ids) {
        expect(isHarness(id)).toBe(true);
        expect(harnessDescriptor(id)?.id).toBe(id);
        expect(harnessLabel(id)).toBe(`${id} CLI`);
        expect(harnessName(id)).toBe(id);
        expect(capsOf(id).resumable).toBe(true);
      }
    } finally {
      forgetHarnesses();
      describeHarnesses(fakeIntegrated().harnesses());
    }
  });
});
