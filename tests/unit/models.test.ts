import { beforeEach, describe, expect, it } from "vitest";
import { commandModel, modelLabel, modelsOf, mostCapable, offeredModels, sameModel } from "$lib/models";
import type { HarnessId } from "$lib/core";
import { heardCatalog, resetCatalogs } from "$lib/modelCatalog.svelte";
import { HARNESSES } from "$lib/harness.svelte";

describe("the models an agent offers", () => {
  it("offers Claude Code the aliases its command line takes, the most capable first", () => {
    expect(modelsOf("claude-code").map((option) => option.model)).toEqual([
      "fable",
      "opus",
      "sonnet",
      "haiku",
    ]);
    expect(mostCapable().model).toBe("fable");
  });

  it("offers Codex its own default under the name Codex", () => {
    expect(modelsOf("codex")).toEqual([{ agent: "codex", model: "default", label: "Codex" }]);
  });

  it("belongs each model to one agent", () => {
    for (const agent of HARNESSES) {
      for (const option of modelsOf(agent)) expect(option.agent).toBe(agent);
    }
    expect(sameModel({ agent: "claude-code", model: "opus" }, { agent: "codex", model: "opus" })).toBe(false);
  });

  it("shows a name the list does not hold as it is written", () => {
    expect(modelLabel("claude-code", "opus")).toBe("Opus");
    expect(modelLabel("claude-code", "claude-opus-5-5")).toBe("claude-opus-5-5");
  });
});

describe("what a workflow picker offers", () => {
  beforeEach(() => resetCatalogs());

  it("offers Codex its default first, then the models Codex listed, by their names", () => {
    heardCatalog("codex", null, "work", [
      { value: "gpt-6.2-sol", name: "GPT-6.2-Sol" },
      { value: "gpt-6.1-luna", name: "GPT-6.1-Luna (preview)" },
    ]);
    heardCatalog("codex", null, null, [
      { value: "gpt-6.2-sol", name: "GPT-6.2-Sol" },
      { value: "gpt-5-mini", name: null },
    ]);
    expect(offeredModels("codex")).toEqual([
      { agent: "codex", model: "default", label: "Codex" },
      { agent: "codex", model: "gpt-6.2-sol", label: "GPT-6.2-Sol" },
      { agent: "codex", model: "gpt-6.1-luna", label: "GPT-6.1-Luna" },
      { agent: "codex", model: "gpt-5-mini", label: "gpt-5-mini" },
    ]);
  });

  it("offers Codex its default alone where no list has been heard", () => {
    expect(offeredModels("codex")).toEqual(modelsOf("codex"));
  });

  it("offers Claude Code its aliases alone, whatever its list says", () => {
    heardCatalog("claude-code", null, null, [{ value: "claude-opus-5-5", name: "Opus 5.5" }]);
    expect(offeredModels("claude-code")).toEqual(modelsOf("claude-code"));
  });
});

describe("an agent whose models only its conversations list", () => {
  beforeEach(() => resetCatalogs());
  const agy = "antigravity" as HarnessId;

  it("offers Antigravity CLI no model until a conversation of it lists some, then those by their names", () => {
    expect(offeredModels(agy)).toEqual([]);
    heardCatalog(agy, null, null, [
      { value: "gemini-4-neon", name: "Gemini 4 Neon" },
      { value: "gemini-4-carbon", name: "Gemini 4 Carbon" },
    ]);
    expect(offeredModels(agy)).toEqual([
      { agent: agy, model: "gemini-4-neon", label: "Gemini 4 Neon" },
      { agent: agy, model: "gemini-4-carbon", label: "Gemini 4 Carbon" },
    ]);
    expect(modelLabel(agy, "gemini-4-carbon")).toBe("Gemini 4 Carbon");
  });

  it("gives its command line no model for the default, and Claude Code default as before", () => {
    expect(commandModel(agy, "default")).toBeNull();
    expect(commandModel(agy, "gemini-4-neon")).toBe("gemini-4-neon");
    expect(commandModel("codex", "default")).toBeNull();
    expect(commandModel("claude-code", "default")).toBe("default");
  });
});


describe("model metadata from a harness description", () => {
  it("uses described order, labels, tiers and prefix for presets and efforts", async () => {
    const { describeHarnesses } = await import("$lib/harness.svelte");
    const { madeUp } = await import("../madeUpHarness");
    const { modelTier } = await import("$lib/models");
    const { agentEfforts, newAgent, shippedAgents } = await import("$lib/agents.svelte");
    const { defaultWorkflow } = await import("$lib/workflows.svelte");
    const description = madeUp("described-models", { heard: true });
    description.models = [
      { id: "large", label: "Large", tier: 0 },
      { id: "review", label: "Review", tier: 1 },
      { id: "work", label: "Work", tier: 2 },
    ];
    description.efforts = ["brief", "deep"];
    description.modelPrefix = "provider-";
    describeHarnesses([description]);
    const order = [...HARNESSES];
    HARNESSES.splice(0, HARNESSES.length, description.id);
    try {
      expect(modelsOf(description.id).map((model) => model.label)).toEqual(["Large", "Review", "Work"]);
      expect(mostCapable().model).toBe("large");
      expect(modelTier(description.id, "provider-review-2[1m]")).toBe(1);
      expect(agentEfforts(null)).toEqual(["brief", "deep"]);
      expect(newAgent().model).toEqual({ harness: description.id, model: "work" });
      expect(shippedAgents().find((agent) => agent.title === "Reviewer")?.model?.model).toBe("review");
      expect(defaultWorkflow().orchestrator).toEqual({ agent: description.id, model: "large" });
    } finally {
      HARNESSES.splice(0, HARNESSES.length, ...order);
    }
  });
});


it("uses an empty harness for presets before descriptions or with no heard harness", async () => {
  const { modelAtTier } = await import("$lib/models");
  const { describeHarnesses } = await import("$lib/harness.svelte");
  const { madeUp } = await import("../madeUpHarness");
  const order = [...HARNESSES];
  const quiet = madeUp("quiet-presets");
  describeHarnesses([quiet]);
  try {
    HARNESSES.splice(0);
    expect(modelAtTier(0).agent).toBe("");
    HARNESSES.push(quiet.id);
    expect(modelAtTier(0)).toEqual({ agent: "", model: "default", label: "" });
  } finally {
    HARNESSES.splice(0, HARNESSES.length, ...order);
  }
});
