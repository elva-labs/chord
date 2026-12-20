import { beforeEach, describe, expect, it } from "vitest";
import { modelRecords, restoreModels, keepRun, keepRunSettings, ranOn, resetModels } from "$lib/sessionModels";

beforeEach(() => {
  localStorage.clear();
  resetModels();
});

describe("what a conversation ran on", () => {
  it("merges choices with the newer copy winning conflicts", () => {
    keepRun("one", "codex", "local", null);
    restoreModels([["one", "codex", "core", null], ["two", "codex", "other", null]], true);
    expect(ranOn("one", "codex")?.model).toBe("local");
    expect(ranOn("two", "codex")?.model).toBe("other");
    restoreModels([["one", "codex", "new", null]]);
    expect(ranOn("one", "codex")?.model).toBe("new");
    expect(ranOn("two", "codex")?.model).toBe("other");
  });

  it("keeps a listed conversation past 500 later records and loss of the window mirror", () => {
    keepRun("first", "claude-code", "opus", "high");
    for (let i = 0; i < 501; i++) keepRun(String(i), "claude-code", "other", null);
    resetModels();
    expect(ranOn("first", "claude-code")?.model).toBe("opus");
    const saved = modelRecords();
    localStorage.clear();
    resetModels();
    restoreModels(saved);
    expect(ranOn("first", "claude-code")).toMatchObject({ model: "opus", effort: "high" });
  });

  it("keeps the agent's own settings beside the model and effort, each change leaving the other", () => {
    keepRun("c-1", "codex", "gpt-5-codex", "high");
    keepRunSettings("c-1", "codex", { speed: "priority" });
    expect(ranOn("c-1", "codex")).toEqual({ model: "gpt-5-codex", effort: "high", agentSettings: { speed: "priority" } });
    keepRun("c-1", "codex", "gpt-5-codex", "low");
    expect(ranOn("c-1", "codex")?.agentSettings).toEqual({ speed: "priority" });
    // On another agent the settings are not that agent's.
    keepRun("c-1", "claude-code", "opus", null);
    expect(ranOn("c-1", "claude-code")?.agentSettings).toEqual({});
    expect(ranOn("c-1", "codex")).toBeNull();
  });

  it("outlasts the window, written so the version before reads its first four fields", () => {
    keepRun("c-1", "codex", null, "high");
    keepRunSettings("c-2", "codex", { search: "live" });
    const stored = JSON.parse(localStorage.getItem("chord.models")!) as unknown[][];
    expect(stored).toEqual([
      ["c-1", "codex", null, "high", {}, true, null],
      ["c-2", "codex", null, null, { search: "live" }],
    ]);
    resetModels();
    expect(ranOn("c-2", "codex")).toEqual({ model: null, effort: null, agentSettings: { search: "live" } });
    // Settings all back at their defaults keep nothing for the conversation.
    keepRunSettings("c-2", "codex", {});
    expect(ranOn("c-2", "codex")).toBeNull();
  });

  it("reads only the values that are short words", () => {
    localStorage.setItem("chord.models", JSON.stringify([["c-1", "codex", null, null, { speed: "priority", bad: "a b", n: 1 }]]));
    resetModels();
    expect(ranOn("c-1", "codex")?.agentSettings).toEqual({ speed: "priority" });
  });
});
