import { beforeEach, describe, expect, it, vi } from "vitest";
import { harnesses } from "$lib/harness.svelte";
import { loadPickedWays, pickWay, resetPickedWays, wayPickedIn, wayToStart } from "$lib/pickedWays.svelte";
import { adoptSessionKinds, resetSessionKinds } from "$lib/sessionKind.svelte";

vi.mock("$lib/core", () => ({ core: () => ({}) }));

const KEY = "chord.pickedWays";

beforeEach(() => {
  localStorage.clear();
  resetPickedWays();
  resetSessionKinds();
  harnesses.integrable = ["claude-code", "codex"];
});

describe("the way picked for a project", () => {
  it("is kept over a restart, for that project and harness alone", () => {
    adoptSessionKinds([]);
    pickWay("/one", "claude-code", "integrated");
    resetPickedWays();
    loadPickedWays();
    expect(wayToStart("/one", "claude-code")).toBe("integrated");
    expect(wayToStart("/one", "codex")).toBe("terminal");
    expect(wayToStart("/two", "claude-code")).toBe("terminal");
  });

  it("gives way to a setting changed while the app was closed", () => {
    adoptSessionKinds([]);
    pickWay("/one", "claude-code", "terminal");
    resetPickedWays();
    resetSessionKinds();
    loadPickedWays();
    adoptSessionKinds(["claude-code"]);
    expect(wayPickedIn("/one", "claude-code")).toBeNull();
    expect(wayToStart("/one", "claude-code")).toBe("integrated");
  });

  it("goes when the setting is switched in the file, and stays for the other harness", () => {
    adoptSessionKinds([]);
    pickWay("/one", "claude-code", "integrated");
    pickWay("/one", "codex", "integrated");
    adoptSessionKinds(["claude-code"]);
    adoptSessionKinds([]);
    expect(wayPickedIn("/one", "claude-code")).toBeNull();
    expect(wayPickedIn("/one", "codex")).toBe("integrated");
    expect(JSON.parse(localStorage.getItem(KEY)!)["/one"]).not.toHaveProperty("claude-code");
  });

  it("is not taken for a harness that runs only in a terminal, nor from what does not read", () => {
    harnesses.integrable = [];
    pickWay("/one", "claude-code", "integrated");
    expect(wayToStart("/one", "claude-code")).toBe("terminal");
    harnesses.integrable = ["claude-code"];
    for (const text of ["[", "[]", "7", '{"/one":3}', '{"/one":{"claude-code":null}}', '{"/one":{"claude-code":{"way":"up","setting":"terminal"}}}']) {
      localStorage.setItem(KEY, text);
      loadPickedWays();
      expect(wayPickedIn("/one", "claude-code")).toBeNull();
    }
  });
});
