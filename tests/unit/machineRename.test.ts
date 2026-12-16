import { beforeEach, describe, expect, it, vi } from "vitest";
import { SIGNED_OUT, type AccountMachine, type AccountOverview } from "$lib/core";

const fake = {
  calls: [] as string[],
  fails: null as string | null,
  overviewFails: false,
  name: "Ada's MacBook Pro",
  wait: null as Promise<void> | null,
};

function machines(): AccountMachine[] {
  return [
    { id: "d-here", label: fake.name, platform: "macos", version: "1.0.0", registered: 1, lastSeen: 1, current: true, addedBy: null },
    { id: "d-lab", label: "lab", platform: "linux", version: "1.0.0", registered: 1, lastSeen: 1, current: false, addedBy: null },
  ];
}

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => ({
    accountMachineRename: async (name: string) => {
      fake.calls.push(name);
      if (fake.wait !== null) await fake.wait;
      if (fake.fails !== null) throw new Error(fake.fails);
      fake.name = name;
      return machines();
    },
    accountOverview: async (): Promise<AccountOverview> => {
      if (fake.overviewFails) throw new Error("no answer");
      return { ...SIGNED_OUT, seq: 100 + fake.calls.length, signedIn: true, machineName: fake.name };
    },
  }),
}));

const { NAME_BYTES, cancelRename, keepRename, nameRefused, renaming, startRename } = await import(
  "$lib/machineRename.svelte"
);
const { chordAccount } = await import("$lib/chordAccount.svelte");

beforeEach(() => {
  fake.calls = [];
  fake.fails = null;
  fake.overviewFails = false;
  fake.name = "Ada's MacBook Pro";
  fake.wait = null;
  chordAccount.overview = { ...SIGNED_OUT, seq: 0, signedIn: true, machineName: fake.name };
  chordAccount.machines = machines();
  renaming.open = false;
  renaming.draft = "";
  renaming.error = null;
  renaming.saving = false;
});

describe("nameRefused", () => {
  it("refuses an empty name and one of only space", () => {
    expect(nameRefused("", "Mac")).toBe("Give this Mac a name.");
    expect(nameRefused("   \t ", "PC")).toBe("Give this PC a name.");
  });

  it("refuses a name longer than the account holds, counting bytes", () => {
    expect(nameRefused("a".repeat(NAME_BYTES), "Mac")).toBeNull();
    expect(nameRefused("a".repeat(NAME_BYTES + 1), "Mac")).toBe("That name is too long. Make it shorter.");
    // Four bytes a character: fifteen fit, sixteen do not.
    expect(nameRefused("🖥".repeat(15), "Mac")).toBeNull();
    expect(nameRefused("🖥".repeat(16), "Mac")).not.toBeNull();
  });

  it("measures the name without the space around it", () => {
    expect(nameRefused(`  ${"a".repeat(NAME_BYTES)}  `, "Mac")).toBeNull();
  });

  it("refuses a line break or a tab inside the name", () => {
    expect(nameRefused("Home\nMacBook", "Mac")).toBe("A name can't hold line breaks or tabs.");
    expect(nameRefused("Home\tMacBook", "Mac")).not.toBeNull();
  });
});

describe("renaming this machine", () => {
  it("opens the field with this machine's name", () => {
    startRename();
    expect(renaming.open).toBe(true);
    expect(renaming.draft).toBe("Ada's MacBook Pro");
    expect(renaming.error).toBeNull();
  });

  it("keeps a new name, trimmed, and names this machine by it at once", async () => {
    startRename();
    renaming.draft = "  Home MacBook ";
    expect(await keepRename("Mac")).toBe(true);
    expect(fake.calls).toEqual(["Home MacBook"]);
    expect(renaming.open).toBe(false);
    expect(chordAccount.overview.machineName).toBe("Home MacBook");
    expect(chordAccount.machines?.find((machine) => machine.current)?.label).toBe("Home MacBook");
  });

  it("refuses a name here, sending nothing and keeping the field open", async () => {
    startRename();
    renaming.draft = " ";
    expect(await keepRename("Mac")).toBe(false);
    expect(fake.calls).toEqual([]);
    expect(renaming.open).toBe(true);
    expect(renaming.error).toBe("Give this Mac a name.");
  });

  it("closes without sending when the name is the one held", async () => {
    startRename();
    expect(await keepRename("Mac")).toBe(true);
    expect(fake.calls).toEqual([]);
    expect(renaming.open).toBe(false);
  });

  it("says why the account did not take it, leaving the name and the field as they were", async () => {
    fake.fails = "the account service did not answer";
    startRename();
    renaming.draft = "Home MacBook";
    expect(await keepRename("Mac")).toBe(false);
    expect(renaming.open).toBe(true);
    expect(renaming.saving).toBe(false);
    expect(renaming.error).toBe("The name didn't change: the account service did not answer.");
    expect(chordAccount.overview.machineName).toBe("Ada's MacBook Pro");
  });

  it("closes once the account has it, even where the overview is not read", async () => {
    fake.overviewFails = true;
    startRename();
    renaming.draft = "Home MacBook";
    expect(await keepRename("Mac")).toBe(true);
    expect(renaming.open).toBe(false);
    expect(renaming.error).toBeNull();
  });

  it("sends one rename at a time, and Escape waits for the one on its way", async () => {
    let release = () => {};
    fake.wait = new Promise((resolve) => (release = resolve));
    startRename();
    renaming.draft = "Home MacBook";
    const first = keepRename("Mac");
    expect(renaming.saving).toBe(true);
    expect(await keepRename("Mac")).toBe(false);
    cancelRename();
    expect(renaming.open).toBe(true);
    release();
    expect(await first).toBe(true);
    expect(fake.calls).toEqual(["Home MacBook"]);
    expect(renaming.open).toBe(false);
  });

  it("Escape leaves the name as it was", () => {
    startRename();
    renaming.draft = "Something else";
    renaming.error = "That name is too long. Make it shorter.";
    cancelRename();
    expect(renaming.open).toBe(false);
    expect(renaming.error).toBeNull();
    expect(chordAccount.overview.machineName).toBe("Ada's MacBook Pro");
  });
});
