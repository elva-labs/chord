import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { describeMadeUp } from "../madeUpHarness";
import type { HarnessId } from "$lib/core";
import { adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { askCatalog, catalogEfforts, catalogsOf, catalogName, catalogOf, heardCatalog, resetCatalogs, resolvedModel } from "$lib/modelCatalog.svelte";
import { modelLabel, offeredModels } from "$lib/models";
import { effortScale } from "$lib/integrated.svelte";
import { fullModelName, sessionModelName } from "$lib/sessions.svelte";

const SOL = { value: "gpt-6.2-sol", name: "GPT-6.2-Sol" };
const LUNA = { value: "gpt-6.1-luna", name: "GPT-6.1-Luna (preview)" };
const askCodexCatalog = (project: string, host: string | null, again = false) => askCatalog("codex", project, host, again);

beforeEach(() => resetCatalogs());

describe("what a Codex model is called", () => {
  it("is the name Codex's own list gives it for the account", () => {
    heardCatalog("codex", null, "work", [SOL, LUNA]);
    expect(catalogName("codex", "gpt-6.2-sol", "work")).toBe("GPT-6.2-Sol");
    expect(modelLabel("codex", "gpt-6.2-sol", "work")).toBe("GPT-6.2-Sol");
    expect(sessionModelName({ agent: "codex", model: "gpt-6.2-sol", account: "work", project: "/w" })).toBe("GPT-6.2-Sol");
  });

  it("leaves off a note in brackets, as the composer does", () => {
    heardCatalog("codex", null, null, [LUNA]);
    expect(catalogName("codex", "gpt-6.1-luna")).toBe("GPT-6.1-Luna");
  });

  it("takes another account's name where the account's list has not been heard", () => {
    heardCatalog("codex", null, "work", [SOL]);
    expect(catalogName("codex", "gpt-6.2-sol", "personal")).toBe("GPT-6.2-Sol");
  });

  it("is the id where no list names it", () => {
    heardCatalog("codex", null, "work", [SOL]);
    expect(catalogName("codex", "gpt-7-nova", "work")).toBe("gpt-7-nova");
    expect(sessionModelName({ agent: "codex", model: "gpt-7-nova", account: null, project: "/w" })).toBe("gpt-7-nova");
  });

  it("keeps Codex's own default called Codex", () => {
    heardCatalog("codex", null, null, [{ value: "default", name: "Default" }]);
    expect(modelLabel("codex", "default")).toBe("Codex");
  });

  it("keeps the last list heard for each account", () => {
    heardCatalog("codex", null, "work", [SOL]);
    heardCatalog("codex", null, "work", [LUNA]);
    heardCatalog("codex", null, "work", []);
    expect(catalogOf("codex", null, "work")?.map((model) => model.value)).toEqual(["gpt-6.1-luna"]);
  });
});

describe("what a Claude Code model is called", () => {
  it("is as it always was, whatever its list says", () => {
    heardCatalog("claude-code", null, null, [{ value: "opus", name: "Opus 5.5 (1M)" }]);
    expect(catalogOf("claude-code", null, null)).toBeNull();
    expect(catalogName("claude-code", "opus")).toBeNull();
    expect(modelLabel("claude-code", "opus")).toBe("Opus");
    expect(sessionModelName({ agent: "claude-code", model: "claude-opus-4-1-20250805", account: null, project: "/w" })).toBe(
      "Opus 4.1",
    );
    expect(sessionModelName({ agent: "claude-code", model: null, account: null, project: "/w" })).toBeNull();
  });
});

describe("reading Codex's models where no session has listed them", () => {
  const asked: { project: string; configDir?: string }[] = [];
  let answer: () => Promise<{ models: { value: string; name: string }[] }>;

  beforeEach(() => {
    asked.length = 0;
    answer = async () => ({ models: [SOL] });
    adoptAccounts({ list: { work: { directories: { codex: "~/.codex-work" } } }, everywhere: null, overrides: { "/w": "work" } });
    (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
      harnessModels: (_agent: string, project: string, configDir?: string) => {
        asked.push({ project, configDir });
        return answer();
      },
    };
  });

  afterEach(() => {
    delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
    resetAccounts();
  });

  it("asks under the project's account, in the project, and names the models from it", async () => {
    await askCodexCatalog("/w", null);
    expect(asked).toEqual([{ project: "/w", configDir: "~/.codex-work" }]);
    expect(catalogName("codex", "gpt-6.2-sol", "work")).toBe("GPT-6.2-Sol");
  });

  it("asks once for each account, and not where a session has listed them", async () => {
    await Promise.all([askCodexCatalog("/w", null), askCodexCatalog("/w", null)]);
    await askCodexCatalog("/w", null);
    expect(asked).toHaveLength(1);
    heardCatalog("codex", null, null, [LUNA]);
    await askCodexCatalog("/elsewhere", null);
    expect(asked).toHaveLength(1);
  });

  it("asks for a project on another machine of the Codex there, and names its models from it", async () => {
    const remote = "chord://box/w";
    heardCatalog("codex", null, null, [{ value: "gpt-6.2-sol", name: "Sol here" }]);
    answer = async () => ({ models: [SOL] });
    await askCodexCatalog(remote, "chord://box");
    expect(asked.map((one) => one.project)).toEqual([remote]);
    expect(catalogOf("codex", "chord://box", null)?.map((model) => model.name)).toEqual(["GPT-6.2-Sol"]);
    expect(catalogName("codex", "gpt-6.2-sol", null, "chord://box")).toBe("GPT-6.2-Sol");
    expect(catalogName("codex", "gpt-6.2-sol", null)).toBe("Sol here");
    expect(sessionModelName({ agent: "codex", model: "gpt-6.2-sol", account: null, project: remote })).toBe(
      "GPT-6.2-Sol",
    );
  });

  it("asks again where Codex listed no models, only when the user asks", async () => {
    answer = async () => ({ models: [] });
    await askCodexCatalog("/w", null);
    answer = async () => ({ models: [SOL] });
    await askCodexCatalog("/w", null);
    expect(asked).toHaveLength(1);
    await askCodexCatalog("/w", null, true);
    expect(asked).toHaveLength(2);
    expect(catalogOf("codex", null, "work")).not.toBeNull();
  });

  it("asks again where Codex could not say, only when the user asks", async () => {
    answer = () => Promise.reject(new Error("codex: not found"));
    await askCodexCatalog("/w", null);
    expect(catalogOf("codex", null, "work")).toBeNull();
    answer = async () => ({ models: [SOL] });
    await askCodexCatalog("/w", null, true);
    expect(asked).toHaveLength(2);
    expect(catalogOf("codex", null, "work")).not.toBeNull();
  });
});

describe("what a Claude Code alias is called in full", () => {
  it("reads the model an alias stands for, as the agent said, and the alias where it has not", () => {
    const session = { agent: "claude-code" as const, model: "fable", account: null, project: "/w" };
    expect(sessionModelName(session)).toBe("Fable");
    heardCatalog("claude-code", null, null, [
      { value: "fable", name: "Fable", resolved: "claude-fable-5-2" },
      { value: "haiku", name: "Haiku" },
    ]);
    expect(resolvedModel("claude-code", "fable")).toBe("claude-fable-5-2");
    expect(resolvedModel("claude-code", "haiku")).toBeNull();
    expect(sessionModelName(session)).toBe("Fable 5.2");
    expect(fullModelName("claude-code", "haiku", null, "/w")).toBe("Haiku");
    expect(fullModelName("claude-code", "fable", "work", "/w")).toBe("Fable");
  });
});

describe("a harness the window knows by its description alone", () => {
  it("goes by its list's names only where it says it lists its models", () => {
    const plain = describeMadeUp("plain");
    const listing = describeMadeUp("listing", { listsModels: true });
    heardCatalog(plain, null, null, [SOL]);
    heardCatalog(listing, null, null, [SOL]);
    expect(catalogName(plain, "gpt-6.2-sol")).toBeNull();
    expect(modelLabel(plain, "gpt-6.2-sol")).toBe("gpt-6.2-sol");
    expect(catalogName(listing, "gpt-6.2-sol")).toBe("GPT-6.2-Sol");
    expect(modelLabel(listing, "gpt-6.2-sol")).toBe("GPT-6.2-Sol");
  });
});

describe("reading Antigravity CLI's models where no conversation has listed them", () => {
  const antigravity = "antigravity" as HarnessId;
  const asked: string[] = [];
  let answer: () => Promise<{ models: { value: string; name: string | null; efforts: string[] }[] }>;

  beforeEach(() => {
    asked.length = 0;
    answer = async () => ({ models: [{ value: "model-a", name: "Model A", efforts: ["low", "high"] }] });
    (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
      harnessModels: (_agent: string, project: string) => {
        asked.push(project);
        return answer();
      },
    };
  });

  afterEach(() => {
    delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
  });

  it("asks once in the project, and names the models and their efforts from it", async () => {
    await Promise.all([askCatalog(antigravity, "/w", null), askCatalog(antigravity, "/w", null)]);
    expect(asked).toEqual(["/w"]);
    expect(catalogName(antigravity, "model-a")).toBe("Model A");
    expect(catalogEfforts(antigravity, "model-a")).toEqual(["low", "high"]);
  });

  it("asks again where it could not say only when the user asks, not for each start", async () => {
    answer = async () => {
      throw new Error("Antigravity CLI is not signed in");
    };
    await askCatalog(antigravity, "/w", null);
    expect(catalogOf(antigravity, null, null)).toBeNull();
    answer = async () => ({ models: [{ value: "model-a", name: "Model A", efforts: [] }] });
    await askCatalog(antigravity, "/w", null);
    await askCatalog(antigravity, "/w", null);
    expect(asked).toHaveLength(1);
    await askCatalog(antigravity, "/w", null, true);
    expect(asked).toHaveLength(2);
    expect(catalogOf(antigravity, null, null)?.map((model) => model.value)).toEqual(["model-a"]);
  });

  it("asks after a conversation's list, which hides none of the efforts the CLI's list gives", async () => {
    answer = async () => ({ models: [{ value: "gemini-4-neon", name: "Gemini 4 Neon", efforts: ["low", "medium", "high", "xhigh"] }] });
    // A conversation on carbon lists efforts for carbon alone.
    heardCatalog(antigravity, null, null, [
      { value: "gemini-4-neon", name: "Gemini 4 Neon", efforts: [] },
      { value: "gemini-4-carbon", name: "Gemini 4 Carbon", efforts: ["low", "medium", "high"] },
      { value: "gemini-pro-orchestrator", name: "Orchestrator", efforts: [] },
    ]);
    await askCatalog(antigravity, "/w", null);
    expect(asked).toEqual(["/w"]);
    expect(catalogEfforts(antigravity, "gemini-4-neon")).toEqual(["low", "medium", "high", "xhigh"]);
    const scale = () => effortScale(catalogsOf(antigravity).map((model) => ({ efforts: [...(model.efforts ?? [])] })));
    expect(scale()).toContain("xhigh");
    // A later conversation's list keeps what the CLI's said.
    heardCatalog(antigravity, null, null, [
      { value: "gemini-4-neon", name: "Gemini 4 Neon", efforts: [] },
      { value: "gemini-4-carbon", name: "Gemini 4 Carbon", efforts: ["low", "medium", "high"] },
    ]);
    expect(catalogEfforts(antigravity, "gemini-4-neon")).toEqual(["low", "medium", "high", "xhigh"]);
    expect(scale()).toContain("xhigh");
    await askCatalog(antigravity, "/w", null);
    expect(asked).toHaveLength(1);
  });

  it("tells apart models whose names differ only in brackets", () => {
    heardCatalog(antigravity, null, null, [
      { value: "gemini-4-neon", name: "Gemini 4 Neon", efforts: ["low", "high"] },
      { value: "gemini-pro-orchestrator-neon", name: "Orchestrator (Neon)", efforts: [] },
      { value: "gemini-pro-orchestrator", name: "Orchestrator (Carbon)", efforts: [] },
      { value: "gemini-pro-orchestrator-argon", name: "Orchestrator (Argon)", efforts: [] },
    ]);
    expect(offeredModels(antigravity).map((model) => model.label)).toEqual([
      "Gemini 4 Neon",
      "Orchestrator (Neon)",
      "Orchestrator (Carbon)",
      "Orchestrator (Argon)",
    ]);
  });

  it("is not asked of a harness the core reads no models for", async () => {
    await askCatalog("claude-code", "/w", null);
    expect(asked).toEqual([]);
  });
});
