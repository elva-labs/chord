import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  OWN_LABEL,
  accountOf,
  accountToStart,
  accounts,
  accountsSettings,
  addAccount,
  editAccount,
  accountHarnesses,
  ownLoginHarnesses,
  adoptAccounts,
  dirFor,
  missingHarness,
  dirsOf,
  loadPicked,
  names,
  overrideOf,
  pickAccount,
  removeAccount,
  reset,
  setEverywhere,
  setOverride,
  slug,
  suggest,
} from "$lib/accounts.svelte";
import { HARNESSES, describeHarnesses, forgetHarnesses } from "$lib/harness.svelte";
import type { AccountDirs, HarnessId } from "$lib/core";
import { fakeIntegrated } from "../fakeIntegrated";

const sent: unknown[] = [];

vi.mock("$lib/persist", () => ({
  persist: (change: unknown) => {
    sent.push(change);
  },
}));

const A = "/repo/one";
const B = "/repo/two";

beforeEach(() => {
  reset();
  sent.length = 0;
});

describe("a name suggests its directories", () => {
  it("spells the name the way a directory does", () => {
    expect(slug("Work")).toBe("work");
    expect(slug("Elva Labs")).toBe("elva-labs");
    expect(slug("  --Ünïcode & more!  ")).toBe("ünïcode-more");
    expect(slug("")).toBe("account");
  });

  it("puts each beside the agent's own, under the home", () => {
    expect(suggest("Work")).toEqual({
      "claude-code": "~/.claude-work",
      codex: "~/.codex-work",
    });
  });
});

describe("adding and removing", () => {
  it("adds an account and sends the accounts whole", () => {
    expect(addAccount("Work", suggest("Work"))).toBeNull();
    expect(names()).toEqual(["Work"]);
    expect(dirFor("Work", "claude-code")).toBe("~/.claude-work");
    expect(dirFor("Work", "codex")).toBe("~/.codex-work");
    expect(sent).toEqual([
      {
        accounts: {
          list: { Work: { directories: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } } },
          everywhere: null,
          overrides: {},
        },
      },
    ]);
  });

  it("takes a directory left blank as the agent's own", () => {
    expect(addAccount(" Lab ", { "claude-code": " /srv/claude ", codex: "  " })).toBeNull();
    expect(names()).toEqual(["Lab"]);
    expect(dirFor("Lab", "claude-code")).toBe("/srv/claude");
    expect(dirFor("Lab", "codex")).toBeUndefined();
  });

  it("keeps explicit Default distinct from an absent harness", () => {
    expect(addAccount("Only Default", { "claude-code": "", codex: "" })).toMatch(/not Default/);
    expect(addAccount("Shared", { "claude-code": "/scratch/shared", codex: "" })).toBeNull();
    expect(accountsSettings().list.Shared).toEqual({ directories: { "claude-code": "/scratch/shared" }, own: ["codex"] });
    expect(missingHarness("Shared", "codex")).toBeNull();
    expect(addAccount("Partial", { "claude-code": "/scratch/partial" })).toBeNull();
    expect(missingHarness("Partial", "codex")).not.toBeNull();
  });

  it("edits one bundle without moving an account sharing its old directory", async () => {
    addAccount("Work", { codex: "/scratch/shared", "future-harness": "/scratch/unknown" } as AccountDirs);
    addAccount("Personal", { codex: "/scratch/shared" });
    setEverywhere("Work"); setOverride(A, "Work"); pickAccount(B, "Work");
    expect(await editAccount("Work", "Team", { codex: "/scratch/new", "future-harness": "/scratch/unknown" } as AccountDirs)).toBeNull();
    expect(dirFor("Personal", "codex")).toBe("/scratch/shared");
    expect(dirFor("Team", "codex")).toBe("/scratch/new");
    expect(accounts.everywhere).toBe("Team");
    expect(accounts.overrides[A]).toBe("Team");
    expect(accounts.picked[B]).toBe("Team");
    removeAccount("Team");
    expect(dirFor("Personal", "codex")).toBe("/scratch/shared");
    expect(accounts.picked[B]).toBeUndefined();
  });

  it("refuses a name that will not do, and says why", () => {
    expect(addAccount("", suggest(""))).toMatch(/needs a name/);
    expect(addAccount("Work", suggest("Work"))).toBeNull();
    expect(addAccount("work", suggest("work"))).toMatch(/already/);
    // The harnesses' own login goes by Default, in any case, which no account
    // can take.
    for (const own of [OWN_LABEL, OWN_LABEL.toLowerCase(), ` ${OWN_LABEL.toUpperCase()} `])
      expect(addAccount(own, suggest("x"))).toBe("Default is the harnesses' own login, so no account can be called that.");
    expect(addAccount("x".repeat(41), suggest("x"))).toMatch(/at most/);
    expect(addAccount("Blank", {})).toMatch(
      /at least one login/,
    );
    expect(names()).toEqual(["Work"]);
  });

  it("removing an account sends its projects back to the rest", () => {
    addAccount("Work", suggest("Work"));
    addAccount("Lab", suggest("Lab"));
    setEverywhere("Work");
    setOverride(A, "Work");
    setOverride(B, "Lab");
    removeAccount("Work");
    expect(names()).toEqual(["Lab"]);
    expect(accountOf(A)).toBeNull();
    expect(overrideOf(A)).toBeUndefined();
    expect(accountOf(B)).toBe("Lab");
    expect(accountsSettings().everywhere).toBeNull();
  });
});

describe("which account a project runs under", () => {
  beforeEach(() => {
    addAccount("Work", suggest("Work"));
    addAccount("Lab", suggest("Lab"));
  });

  it("is the one for every project unless the project has a word of its own", () => {
    expect(accountOf(A)).toBeNull();
    setEverywhere("Work");
    expect(accountOf(A)).toBe("Work");
    expect(accountOf(B)).toBe("Work");
    setOverride(B, null);
    expect(accountOf(B)).toBeNull();
    expect(overrideOf(B)).toBeNull();
    setOverride(B, "Lab");
    expect(accountOf(B)).toBe("Lab");
    setOverride(B, undefined);
    expect(accountOf(B)).toBe("Work");
    expect(overrideOf(B)).toBeUndefined();
  });

  it("ignores a choice naming an account there is not", () => {
    setEverywhere("Nope");
    expect(accountsSettings().everywhere).toBeNull();
    setOverride(A, "Nope");
    expect(overrideOf(A)).toBeUndefined();
  });

  it("lists every account's directories for the agents' state", () => {
    expect(dirsOf()).toEqual([
      { "claude-code": "~/.claude-lab", codex: "~/.codex-lab" },
      { "claude-code": "~/.claude-work", codex: "~/.codex-work" },
    ]);
  });
});

describe("which account a new session starts under", () => {
  beforeEach(() => {
    localStorage.clear();
    addAccount("Work", suggest("Work"));
    addAccount("Lab", suggest("Lab"));
  });

  it("is the one picked there last where the project names none, else the project's", () => {
    setEverywhere("Work");
    expect(accountToStart(A)).toBe("Work");
    pickAccount(A, "Lab");
    expect(accountToStart(A)).toBe("Lab");
    expect(accountToStart(B)).toBe("Work");
    pickAccount(A, null);
    expect(accountToStart(A)).toBeNull();
    setOverride(A, "Work");
    expect(accountToStart(A)).toBe("Work");
  });

  it("forgets a pick whose account is gone", () => {
    pickAccount(A, "Lab");
    removeAccount("Lab");
    expect(accountToStart(A)).toBeNull();
    pickAccount(B, "Nope");
    expect(accounts.picked[B]).toBeUndefined();
  });

  it("keeps the picks between runs, dropping what does not read", () => {
    pickAccount(A, "Lab");
    pickAccount(B, null);
    accounts.picked = {};
    loadPicked();
    expect(accounts.picked).toEqual({ [A]: "Lab", [B]: null });
    localStorage.setItem("chord.pickedAccounts", JSON.stringify({ [A]: 3, [B]: "Work" }));
    loadPicked();
    expect(accounts.picked).toEqual({ [B]: "Work" });
    localStorage.setItem("chord.pickedAccounts", "{");
    loadPicked();
    expect(accounts.picked).toEqual({ [B]: "Work" });
  });
});

describe("taking the core's word", () => {
  it("keeps what is well formed and drops a choice the list does not hold", () => {
    adoptAccounts({
      list: {
        Work: { directories: { "claude-code": "~/.claude-work" } },
        Bad: "nope" as unknown as { directories: {} },
      },
      everywhere: "Gone",
      overrides: { [A]: "Work", [B]: "Gone", "/c": null },
    });
    expect(names()).toEqual(["Work"]);
    expect(accountsSettings().everywhere).toBeNull();
    expect(accountOf(A)).toBe("Work");
    expect(overrideOf(B)).toBeUndefined();
    expect(overrideOf("/c")).toBeNull();
    expect(sent).toEqual([]);
  });

  it("reads a settings object without accounts as none", () => {
    addAccount("Work", suggest("Work"));
    adoptAccounts(undefined);
    expect(names()).toEqual([]);
    expect(accountOf(A)).toBeNull();
  });
});

/** The accounts the pins hold, as the core hands them to the window. */
const PINNED = {
  Both: { directories: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } },
  "Claude alone": { directories: { "claude-code": "~/.claude-solo" } },
  "Codex alone": { directories: { codex: "~/.codex-solo" } },
  Home: { directories: { "claude-code": "~", codex: "~/.codex-home" } },
  Windows: { directories: { "claude-code": "C:\\Users\\ada\\.claude-win", codex: "D:\\codex" } },
};

describe("the directory an account names for each harness", () => {
  it("is the one the account holds for it, else the harness's own", () => {
    adoptAccounts({ list: PINNED, everywhere: null, overrides: {} });
    const read: Record<string, Record<string, string | undefined>> = {};
    for (const name of [null, ...names(), "Gone"]) {
      const dirs: Record<string, string | undefined> = {};
      for (const harness of HARNESSES) dirs[harness] = dirFor(name, harness);
      read[name ?? OWN_LABEL] = dirs;
    }
    expect(read).toEqual({
      Default: { "claude-code": undefined, codex: undefined },
      Both: { "claude-code": "~/.claude-work", codex: "~/.codex-work" },
      "Claude alone": { "claude-code": "~/.claude-solo", codex: undefined },
      "Codex alone": { "claude-code": undefined, codex: "~/.codex-solo" },
      Home: { "claude-code": "~", codex: "~/.codex-home" },
      Windows: { "claude-code": "C:\\Users\\ada\\.claude-win", codex: "D:\\codex" },
      Gone: { "claude-code": undefined, codex: undefined },
    });
  });
});

describe("a harness the window learns of from the core", () => {
  /** The two harnesses of today and a third, described as the core would. */
  function withThird() {
    const today = fakeIntegrated().harnesses();
    forgetHarnesses();
    describeHarnesses([
      ...today,
      { ...today[1], id: "third" as HarnessId, product: "Third", name: "Third", binary: "third", dirVar: "THIRD_HOME", defaultDir: ".third" },
    ]);
  }

  afterEach(() => {
    forgetHarnesses();
    describeHarnesses(fakeIntegrated().harnesses());
  });

  it("has its directory kept, answered by its id and sent back as it came", () => {
    withThird();
    adoptAccounts({
      list: {
        Work: { directories: { "claude-code": "~/.claude-work", third: "~/.third-work" } as AccountDirs },
        "Third alone": { directories: { third: "~/.third-solo" } as AccountDirs },
      },
      everywhere: null,
      overrides: {},
    });
    const third = "third" as HarnessId;
    expect(dirFor("Work", third)).toBe("~/.third-work");
    expect(dirFor("Work", "codex")).toBeUndefined();
    expect(dirFor("Third alone", third)).toBe("~/.third-solo");
    expect(dirFor("Third alone", "claude-code")).toBeUndefined();
    expect(dirFor(null, third)).toBeUndefined();
    expect(suggest("Lab")).toEqual({ "claude-code": "~/.claude-lab", codex: "~/.codex-lab", third: "~/.third-lab" });
    setEverywhere("Work");
    expect(sent).toEqual([
      {
        accounts: {
          list: {
            Work: { directories: { "claude-code": "~/.claude-work", third: "~/.third-work" } },
            "Third alone": { directories: { third: "~/.third-solo" } },
          },
          everywhere: "Work",
          overrides: {},
        },
      },
    ]);
  });

  it("answers no other harness's directory for a harness the account does not name", () => {
    adoptAccounts({
      list: { Work: { directories: { "claude-code": "~/.claude-work", unknown: "~/.unknown" } as AccountDirs } },
      everywhere: null,
      overrides: {},
    });
    expect(dirFor("Work", "codex")).toBeUndefined();
    expect(dirFor("Work", "unknown" as HarnessId)).toBe("~/.unknown");
    expect(accountsSettings().list.Work).toEqual({ directories: { "claude-code": "~/.claude-work", unknown: "~/.unknown" } });
  });

  it("names no directory for a harness no variable moves, though the account holds one", () => {
    adoptAccounts({
      list: { Work: { directories: { "claude-code": "~/.claude-work", antigravity: "~/.agy-work" } as AccountDirs } },
      everywhere: null,
      overrides: {},
    });
    expect(dirFor("Work", "antigravity" as HarnessId)).toBeUndefined();
    expect(dirFor("Work", "claude-code")).toBe("~/.claude-work");
    expect(accountHarnesses()).toEqual(["claude-code", "codex"]);
    expect(ownLoginHarnesses()).toEqual(["antigravity"]);
    expect(suggest("Lab")).toEqual({ "claude-code": "~/.claude-lab", codex: "~/.codex-lab" });
  });

  it("keeps an entry under any key through a read and a save, __proto__ among them", () => {
    const given = JSON.parse(
      '{ "list": { "Work": { "directories": { "claude-code": "~/.claude-work", "__proto__": "~/.proto", "constructor": "~/.constructor", "": "~/.empty" } } }, "everywhere": null, "overrides": {} }',
    );
    adoptAccounts(given);
    setEverywhere("Work");
    const saved = (sent.at(-1) as { accounts: { list: Record<string, { directories: object }> } }).accounts;
    const entries = Object.entries(saved.list.Work.directories).sort();
    expect(entries).toEqual([
      ["", "~/.empty"],
      ["__proto__", "~/.proto"],
      ["claude-code", "~/.claude-work"],
      ["constructor", "~/.constructor"],
    ]);
    expect(Object.getPrototypeOf(saved.list.Work.directories)).toBe(Object.prototype);
    expect(JSON.parse(JSON.stringify(saved)).list.Work.directories).toEqual(
      JSON.parse(JSON.stringify(given.list.Work.directories)),
    );
  });
});

it("refuses an absent harness entry but keeps intentional Default logins", () => {
  accounts.list = { Studio: { "claude-code": "~/.claude-studio" }, Lab: { codex: "~/.codex-lab" } };
  expect(missingHarness("Studio", "codex")).toBe(
    "The account Studio has no Codex directory. Choose Lab, or Default for Codex.",
  );
  accounts.list.Studio.codex = "";
  expect(missingHarness("Studio", "codex")).toBeNull();
  expect(missingHarness("Lab", "codex")).toBeNull();
  expect(missingHarness(null, "codex")).toBeNull();
});
