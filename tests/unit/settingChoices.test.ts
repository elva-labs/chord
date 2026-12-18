import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Conversation } from "$lib/conversation.svelte";
import { agentSettings, effortChoices, effortInUse, heldModel, modeChoices, modeIcon, modeName, modeWord, readsOnlyMode, readsOnlySwitch, readsOnlyWord, workflowChoices } from "$lib/settingChoices";
import { agentEffort, defaultOffered, effortScale, lowerEffort } from "$lib/integrated.svelte";
import type { Agent } from "$lib/agents.svelte";
import type { HarnessId } from "$lib/core";
import { applyDetect, harnessDescriptor, resetHarnesses } from "$lib/harness.svelte";
import { adoptWorkflows, defaultWorkflow, reset as resetWorkflows } from "$lib/workflows.svelte";
import { resetSwitches, switches } from "$lib/switches.svelte";

const MODELS = [
  { value: "haiku", name: "Haiku", description: null, efforts: [] as string[] },
  { value: "sonnet", name: "Sonnet", description: null, efforts: ["low", "medium", "high"] },
];

function ready(model: string | null, effort: string | null, efforts: string[], models = MODELS): Conversation {
  const c = new Conversation(() => 0);
  c.apply({
    type: "ready",
    sessionId: "s",
    model,
    mode: null,
    effort,
    version: null,
    models,
    modes: [],
    efforts,
    commands: [],
  });
  return c;
}

describe("the switch to reading only beside the mode", () => {
  const at = (harness: HarnessId, mode: string, on = true) => readsOnlySwitch(ready(null, null, []), harness, mode, on);
  const word = (harness: HarnessId, mode: string) => readsOnlyWord(ready(null, null, []), harness, mode);

  it("says which mode commands go by, and warns in one that runs anything unasked", () => {
    expect(at("claude-code", "auto")).toEqual({
      about: "File edits are refused and the agent is told to change nothing. Commands go by Auto.",
      warns: false,
      off: false,
    });
    expect(at("claude-code", "bypassPermissions")).toMatchObject({
      about: expect.stringContaining("Bypass runs every command unasked"),
      warns: true,
    });
    expect(at("claude-code", "bypassPermissions", false).warns).toBe(false);
  });

  it("says what a read-only sandbox does to each Codex mode", () => {
    expect(at("codex", "auto").about).toContain("Approvals come to you, and");
    expect(at("codex", "auto-review").about).toContain("Approvals come to you, not Codex's reviewer");
    expect(at("codex", "full-access")).toMatchObject({ about: expect.stringContaining("Approvals come to you"), warns: false });
  });

  it("describes Full access under a reading role in the menu", () => {
    const c = ready(null, null, []);
    c.readsOnly = true;
    c.ready = { ...c.ready!, modes: [{ value: "full-access", name: "Full access", description: "Changes anything and runs anything without asking" }] };
    expect(modeChoices(c, "codex")[0]).toMatchObject({ icon: "lock", about: expect.stringContaining("Approvals come to you") });
    c.readsOnly = false;
    expect(modeChoices(c, "codex")[0]).toMatchObject({ icon: "warn", about: "Changes anything and runs anything without asking" });
  });

  it("names the mode Antigravity works in meanwhile, whichever is chosen", () => {
    expect(readsOnlyMode("antigravity")).toBe("plan");
    expect(word("antigravity", "auto")).toBe("Plan");
    expect(at("antigravity", "auto").about).toBe("Antigravity works in Plan while it reads only. Auto comes back when it ends.");
    expect(at("antigravity", "plan").about).toBe("Antigravity works in Plan while it reads only.");
  });

  it("leaves the mode that asks first off the chip", () => {
    expect(word("claude-code", "default")).toBeNull();
    expect(word("claude-code", "auto")).toBe("Auto");
  });

  it("cannot be turned on where the harness would not hold it, and warns where it is on", () => {
    const known = harnessDescriptor("claude-code")!;
    const was = known.readsOnly;
    known.readsOnly = { by: "asks" };
    try {
      expect(at("claude-code", "default", false).off).toBe(false);
      expect(at("claude-code", "acceptEdits", false).off).toBe(true);
      expect(at("claude-code", "acceptEdits")).toMatchObject({ warns: true, off: false });
    } finally {
      known.readsOnly = was;
    }
  });
});

describe("the effort the session runs at", () => {
  it("is the one the agent names where the model takes efforts", () => {
    expect(effortInUse(ready("claude-sonnet-5-5", "high", ["low", "medium", "high"]))).toBe("high");
  });

  it("is none where the agent offers the model in use with no efforts", () => {
    const c = ready("claude-sonnet-5-5", "high", ["low", "medium", "high"]);
    c.apply({ type: "configured", model: "haiku", mode: null, effort: "high", efforts: [] });
    expect(effortInUse(c)).toBeNull();
  });

  it("is the one the agent names where nothing says which efforts the model takes", () => {
    expect(effortInUse(ready("claude-unknown-9", "high", []))).toBe("high");
    expect(effortInUse(ready("haiku", "high", [], []))).toBe("high");
  });

  it("is none before the agent names one", () => {
    expect(effortInUse(ready("claude-sonnet-5-5", null, ["low", "medium", "high"]))).toBeNull();
  });
});

describe("the efforts a model takes", () => {
  const CODEX = [
    {
      value: "gpt-6.2-sol",
      name: "GPT-6.2-Sol",
      description: null,
      efforts: ["low", "max", "ultra"],
      effortDescriptions: { ultra: "Maximum reasoning with automatic task delegation" },
    },
  ];

  it("are said in the agent's words where it has some, and in the app's where it has none", () => {
    const choices = effortChoices(ready("gpt-6.2-sol", "max", ["low", "max", "ultra"], CODEX));
    expect(choices.map(({ value, name, about, on }) => [value, name, about, on])).toEqual([
      ["low", "Low", "Quick, little thinking", false],
      ["max", "Max", "Slowest, for the hardest problems", true],
      ["ultra", "Ultra", "Maximum reasoning with automatic task delegation", false],
    ]);
  });

  it("go from the least to the most as the agent's models list them", () => {
    const scale = effortScale([
      { efforts: ["low", "high"] },
      { efforts: ["medium", "high", "max", "ultra"] },
      { efforts: ["none", "low"] },
    ]);
    expect(scale).toEqual(["none", "low", "medium", "high", "max", "ultra"]);
  });

  it("fall from ultra to the highest below it that the model takes", () => {
    const scale = effortScale([{ efforts: ["low", "medium", "high", "xhigh", "max", "ultra"] }]);
    expect(lowerEffort("ultra", ["low", "medium", "high", "xhigh", "max"], scale)).toBe("max");
    expect(lowerEffort("ultra", ["low", "medium"], [])).toBe("medium");
    expect(lowerEffort("turbo", ["low"], scale)).toBeNull();
  });
});

describe("the model a session given none runs on", () => {
  const model = (value: string, isDefault = false) => ({
    value,
    name: value,
    description: null,
    efforts: [] as string[],
    ...(isDefault ? { isDefault } : {}),
  });
  const on = (models: ReturnType<typeof model>[], defaultModel?: string | null) =>
    defaultOffered({ ...ready(null, null, [], models).ready!, defaultModel }).value;

  it("is the one the user's configuration names, where the agent offers it", () => {
    const models = [model("gpt-a"), model("gpt-b", true), model("gpt-c")];
    expect(on(models, "gpt-c")).toBe("gpt-c");
    // Not offered: the agent's own mark decides.
    expect(on(models, "gpt-gone")).toBe("gpt-b");
  });

  it("is the one the agent marks, else its default entry, else the first it lists", () => {
    expect(on([model("gpt-a"), model("gpt-b", true)])).toBe("gpt-b");
    expect(on([model("sonnet"), model("default")])).toBe("default");
    expect(on([model("gpt-a"), model("gpt-b")])).toBe("gpt-a");
  });
});

describe("the mode the session runs in", () => {
  function inMode(mode: string): Conversation {
    const c = ready("claude-sonnet-5-5", null, []);
    c.apply({
      type: "configured",
      model: "claude-sonnet-5-5",
      mode,
      effort: null,
      efforts: [],
    });
    c.ready = {
      ...c.ready!,
      modes: [
        { value: "default", name: "Default", description: null },
        { value: "auto", name: "Auto", description: null },
      ],
    };
    return c;
  }

  it("is named as the agent names a mode it offers, and in plain words otherwise", () => {
    expect(modeName(inMode("auto"), "auto")).toBe("Auto");
    expect(modeName(inMode("auto"), "bypassPermissions")).toBe("Bypass permissions");
    expect(modeName(inMode("auto"), "untrusted, workspace-write")).toBe("Untrusted, workspace write");
  });

  it("is listed where it goes when it comes from the agent's own settings, saying it does not come back once left", () => {
    const choices = modeChoices(inMode("bypassPermissions"), "claude-code");
    expect(choices.map((choice) => [choice.name, choice.on])).toEqual([
      ["Default", false],
      ["Auto", false],
      ["Bypass permissions", true],
    ]);
    expect(choices[2].about).toMatch(/^Runs anything without asking\. .*comes back only in a new session/);
    expect(modeChoices(inMode("auto"), "claude-code").map((choice) => choice.name)).toEqual(["Default", "Auto"]);
    // One nothing says the reach of comes first.
    expect(modeChoices(inMode("untrusted, workspace-write"), "codex")[0]).toMatchObject({
      name: "Untrusted, workspace write",
      icon: "shield",
      on: true,
    });
  });

  it("are listed from the one that may do least to the one that may do most", () => {
    for (const [harness, names] of [
      ["claude-code", ["Plan", "Default", "Don't ask", "Accept edits", "Auto"]],
      ["codex", ["Read only", "Auto", "Auto review", "Full access"]],
      ["antigravity", ["Plan", "Default", "Accept edits", "Auto"]],
    ] as const) {
      const c = ready(null, null, []);
      const modes = harnessDescriptor(harness)!.modes.filter((mode) => mode.startable);
      c.ready = { ...c.ready!, modes: modes.map((mode) => ({ value: mode.id, name: mode.label, description: mode.description })) };
      const choices = modeChoices(c, harness);
      expect(choices.map((choice) => choice.name)).toEqual(names);
      for (const choice of choices) expect(choice.about).not.toBeNull();
    }
  });

  it("is a word or two and an icon on the chip, a warning only where nothing is asked", () => {
    const c = ready(null, null, []);
    const drawn = (harness: HarnessId, modes: string[]) => modes.map((mode) => [modeWord(c, mode), modeIcon(harness, mode)]);
    expect(drawn("claude-code", ["plan", "default", "acceptEdits", "auto", "dontAsk", "bypassPermissions"])).toEqual([
      ["Plan", "lock"],
      ["Default", "shield"],
      ["Edits", "shield"],
      ["Auto", "shield"],
      ["Dont ask", "shield"],
      ["Bypass", "warn"],
    ]);
    expect(drawn("codex", ["read-only", "untrusted, workspace-write", "auto-review", "full-access", "never, read-only", "on-request, danger-full-access"])).toEqual([
      ["Read only", "lock"],
      ["Ask first", "shield"],
      ["Auto review", "shield"],
      ["Full access", "warn"],
      ["Never, read only", "lock"],
      ["On request, danger full access", "warn"],
    ]);
    expect(drawn("antigravity", ["accept-edits", "plan"])).toEqual([
      ["Edits", "shield"],
      ["Plan", "lock"],
    ]);
  });
});

describe("the workflows a new conversation can follow", () => {
  const codexFlow = { ...defaultWorkflow(), name: "Codex directs", orchestrator: { agent: "codex" as const, model: "default" } };

  beforeEach(() => {
    resetWorkflows();
    switches.agents = false;
    applyDetect(
      { id: "claude-code", path: "/bin/claude", caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
      true,
    );
  });
  afterEach(() => {
    resetHarnesses();
    resetSwitches();
  });

  it("are none first, then each workflow with who directs, works and reviews, the one followed ticked", () => {
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: {} });
    expect(workflowChoices("claude-code", "Claude", null)).toEqual([
      { value: "", name: "No workflow", about: "Claude works alone, on the model you pick", on: true },
      { value: "Build and review", name: "Build and review", about: "Fable directs, Sonnet works, Opus reviews", on: false },
    ]);
    expect(workflowChoices("claude-code", "Claude", defaultWorkflow()).map((choice) => choice.on)).toEqual([false, true]);
  });

  it("say why one directed by an agent that is not here cannot be chosen", () => {
    adoptWorkflows({ list: [defaultWorkflow(), codexFlow], default: null, overrides: {} });
    expect(workflowChoices("claude-code", "Claude", null)[2]).toEqual({
      value: "Codex directs",
      name: "Codex directs",
      about: "Directed by Codex, which is not installed here",
      on: false,
      off: true,
    });
    applyDetect(
      { id: "codex", path: "/bin/codex", caps: { resumable: true, titles: true, acp: false, integrated: false }, fromLoginShell: true },
      true,
    );
    expect(workflowChoices("claude-code", "Claude", null)[2].about).toBe("Directed by Codex, which runs only in a terminal");
  });

  it("keep the one the session follows though the settings dropped it", () => {
    adoptWorkflows({ list: [codexFlow], default: null, overrides: {} });
    expect(workflowChoices("claude-code", "Claude", defaultWorkflow()).map((choice) => [choice.name, choice.on])).toEqual([
      ["No workflow", false],
      ["Build and review", true],
      ["Codex directs", false],
    ]);
  });

  it("list only the one the session follows while agents and teams are on", () => {
    switches.agents = true;
    adoptWorkflows({ list: [defaultWorkflow(), codexFlow], default: null, overrides: {} });
    expect(workflowChoices("claude-code", "Claude", null).map((choice) => choice.name)).toEqual(["No workflow"]);
    expect(workflowChoices("claude-code", "Claude", defaultWorkflow()).map((choice) => [choice.name, choice.on])).toEqual([
      ["No workflow", false],
      ["Build and review", true],
    ]);
  });
});

describe("the model a workflow holds its orchestrator to", () => {
  const FABLE = [...MODELS, { value: "fable", name: "Fable 5.2 (most capable)", description: null, efforts: [] }];

  it("is the workflow's until the run says, then the one the run says it is on, named as the agent offers it", () => {
    expect(heldModel(new Conversation(() => 0), defaultWorkflow())).toBe("Fable");
    expect(heldModel(ready("claude-fable-5-2", null, [], FABLE), defaultWorkflow())).toBe("Fable 5.2");
    expect(heldModel(ready("fable", null, []), defaultWorkflow())).toBe("Fable");
    // A run on another model than the workflow's is named by its own.
    expect(heldModel(ready("claude-sonnet-5-5", null, [], FABLE), defaultWorkflow())).toBe("Sonnet");
    expect(heldModel(ready("claude-unlisted-9", null, []), defaultWorkflow())).toBe("claude-unlisted-9");
  });
});

describe("what an agent sets a session to", () => {
  const agent = (model: Agent["model"], effort: string | null, readsOnly = false): Agent => ({
    key: "k",
    kind: "own",
    title: "Checker",
    firstLine: "",
    text: "",
    model,
    effort,
    readsOnly,
  });

  it("is its model by the agent's name for it, its effort lowered to one the model takes, and reading only", () => {
    const c = ready("claude-sonnet-5-5", "high", ["low", "medium", "high"]);
    const checker = agent({ harness: "claude-code", model: "sonnet" }, "max", true);
    expect(agentEffort(c, checker, "claude-code")).toBe("high");
    expect(agentSettings(c, checker, "claude-code")).toBe("Runs on Sonnet · High · Reads only");
  });

  it("names a model the agent does not offer as Chord does", () => {
    const c = ready("claude-sonnet-5-5", null, ["low", "medium", "high"]);
    expect(agentSettings(c, agent({ harness: "claude-code", model: "opus" }, null), "claude-code")).toBe("Runs on Opus");
  });

  it("is neither model nor effort on another harness than the agent's model", () => {
    const c = ready("gpt-5-codex", "high", ["low", "medium", "high"]);
    const checker = agent({ harness: "claude-code", model: "opus" }, "high", true);
    expect(agentEffort(c, checker, "codex")).toBeNull();
    expect(agentSettings(c, checker, "codex")).toBe("Reads only");
  });

  it("is the effort alone for an agent that names no model", () => {
    expect(agentSettings(ready("claude-sonnet-5-5", null, ["low", "medium", "high"]), agent(null, "low"), "claude-code")).toBe("Low");
  });
});
