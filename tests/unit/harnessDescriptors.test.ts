import { describe, expect, it } from "vitest";
import type { HarnessDescriptor, HarnessId } from "$lib/core";
import {
  HARNESSES,
  applyDetect,
  describeHarnesses,
  harnessLabel,
  harnessName,
  harnessProfile,
  harnessTag,
  installed,
  isHarness,
} from "$lib/harness.svelte";
import { modelFromKey, offeredHarnesses } from "$lib/models";
import { readWorkflow } from "$lib/workflows.svelte";

// A harness the window has never heard of, as a core might describe it. The
// window's own type knows two harnesses; the id is cast as a third would be.
const gemini = {
  id: "gemini" as HarnessId,
  product: "Gemini CLI",
  name: "Gemini",
  binary: "gemini",
  dirVar: "GEMINI_CLI_HOME",
  defaultDir: ".gemini",
  caps: { resumable: true, titles: false, acp: true, integrated: false },
} satisfies HarnessDescriptor;

describe("the harnesses the core describes", () => {
  it("are the two the core drives, named as it names them", () => {
    expect(HARNESSES).toEqual(["claude-code", "codex"]);
    expect(harnessLabel("claude-code")).toBe("Claude Code");
    expect(harnessName("claude-code")).toBe("Claude");
    expect(harnessLabel("codex")).toBe("Codex");
    expect(harnessTag("claude-code")).toBe("claude");
    expect(harnessTag("codex")).toBe("codex");
    expect(harnessProfile("claude-code").configVar).toBe("CLAUDE_CONFIG_DIR");
    expect(harnessProfile("codex").configVar).toBe("CODEX_HOME");
    expect(isHarness("claude-code")).toBe(true);
    expect(isHarness("gemini")).toBe(false);
    expect(isHarness(7)).toBe(false);
  });

  it("take a harness only the core knows into every list and label", () => {
    expect(modelFromKey("gemini:flash")).toBeNull();
    expect(() => readWorkflow({ name: "W", orchestrator: { agent: "gemini", model: "flash" }, steps: [] })).toThrow(
      "names a harness that is one of claude-code, codex.",
    );

    describeHarnesses([gemini]);
    // Described again, as a second core would, it is not listed twice.
    describeHarnesses([gemini]);

    expect(HARNESSES).toEqual(["claude-code", "codex", "gemini"]);
    expect(isHarness("gemini")).toBe(true);
    expect(harnessLabel(gemini.id)).toBe("Gemini CLI");
    expect(harnessName(gemini.id)).toBe("Gemini");
    expect(harnessTag(gemini.id)).toBe("gemini");
    expect(offeredHarnesses([], [])).toEqual(["claude-code", "codex", "gemini"]);
    expect(modelFromKey("gemini:flash")).toEqual({ agent: "gemini", model: "flash" });

    applyDetect({ id: "gemini", path: "/usr/local/bin/gemini", caps: gemini.caps, fromLoginShell: true }, true);
    applyDetect({ id: "claude-code", path: "/usr/local/bin/claude", caps: null, fromLoginShell: true }, true);
    expect(installed()).toEqual(["claude-code", "gemini"]);
  });
});
