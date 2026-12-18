import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SIGNED_OUT, type AccountMachine, type AccountOverview } from "$lib/core";

const fake = {
  calls: [] as string[],
  fails: null as string | null,
  overviewFails: false,
  name: "Ada's MacBook Pro",
  wait: null as Promise<void> | null,
  overviewWait: null as Promise<void> | null,
  lab: "lab",
  relayReads: 0,
  unlisted: false,
};

function machines(): AccountMachine[] {
  return [
    { id: "d-here", label: fake.name, platform: "macos", version: "1.0.0", registered: 1, lastSeen: 1, current: true, addedBy: null },
    { id: "d-lab", label: fake.lab, platform: "linux", version: "1.0.0", registered: 1, lastSeen: 1, current: false, addedBy: null },
  ];
}

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    accountMachineRename: async (name: string, id?: string) => {
      fake.calls.push(id === undefined ? name : `${id}: ${name}`);
      if (fake.wait !== null) await fake.wait;
      if (fake.fails !== null) throw new Error(fake.fails);
      if (id === undefined) fake.name = name;
      else fake.lab = name;
      return fake.unlisted ? null : machines();
    },
    relayMachines: async () => {
      fake.relayReads += 1;
      return { relay: { state: "connected" }, machines: [] };
    },
    accountOverview: async (): Promise<AccountOverview> => {
      if (fake.overviewWait !== null) await fake.overviewWait;
      if (fake.overviewFails) throw new Error("no answer");
      return { ...SIGNED_OUT, seq: 100 + fake.calls.length, signedIn: true, machineName: fake.name };
    },
  }),
}));

const {
  NAME_BYTES,
  cancelRename,
  closeUnlisted,
  failedOn,
  keepRename,
  leaveRename,
  nameRefused,
  renaming,
  renamingOn,
  resetRename,
  startRename,
} = await import("$lib/machineRename.svelte");
const { chordAccount } = await import("$lib/chordAccount.svelte");

beforeEach(() => {
  fake.calls = [];
  fake.fails = null;
  fake.overviewFails = false;
  fake.name = "Ada's MacBook Pro";
  fake.wait = null;
  fake.overviewWait = null;
  fake.lab = "lab";
  fake.relayReads = 0;
  fake.unlisted = false;
  resetRename();
  chordAccount.overview = { ...SIGNED_OUT, seq: 0, signedIn: true, machineName: fake.name };
  chordAccount.machines = machines();
  renaming.open = false;
  renaming.device = null;
  renaming.was = "";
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

describe("the field around a rename", () => {
  it("stays open until the window names this machine by the new name", async () => {
    let release = () => {};
    fake.overviewWait = new Promise((resolve) => (release = resolve));
    startRename();
    renaming.draft = "Home MacBook";
    const kept = keepRename("Mac");
    await vi.waitFor(() => expect(fake.calls).toEqual(["Home MacBook"]));
    // The account has it and the overview is not read yet: the old name is
    // still the one shown, so the field stays.
    await Promise.resolve();
    expect(chordAccount.overview.machineName).toBe("Ada's MacBook Pro");
    expect(renaming.open).toBe(true);
    release();
    expect(await kept).toBe(true);
    expect(chordAccount.overview.machineName).toBe("Home MacBook");
    expect(renaming.open).toBe(false);
  });

  it("a click away keeps a new name, as Return does", async () => {
    startRename();
    renaming.draft = "Home MacBook";
    await leaveRename("Mac");
    expect(fake.calls).toEqual(["Home MacBook"]);
    expect(renaming.open).toBe(false);
  });

  it("a click away from an empty or unchanged field leaves the name as it was", async () => {
    startRename();
    renaming.draft = "  ";
    await leaveRename("Mac");
    expect(renaming.open).toBe(false);
    expect(renaming.error).toBeNull();
    startRename();
    await leaveRename("Mac");
    expect(renaming.open).toBe(false);
    expect(fake.calls).toEqual([]);
  });

  it("a click away from a name refused for its length keeps the field open with why", async () => {
    startRename();
    renaming.draft = "a".repeat(NAME_BYTES + 1);
    await leaveRename("Mac");
    expect(renaming.open).toBe(true);
    expect(renaming.error).toBe("That name is too long. Make it shorter.");
  });

  it("a click away while a rename is on its way sends nothing more", async () => {
    let release = () => {};
    fake.wait = new Promise((resolve) => (release = resolve));
    startRename();
    renaming.draft = "Home MacBook";
    const first = keepRename("Mac");
    await leaveRename("Mac");
    release();
    await first;
    expect(fake.calls).toEqual(["Home MacBook"]);
  });

  it("a rename refused after the page closed leaves nothing behind for the next time", async () => {
    let release = () => {};
    fake.wait = new Promise((resolve) => (release = resolve));
    fake.fails = "the account service did not answer";
    startRename();
    renaming.draft = "Home MacBook";
    const first = keepRename("Mac");
    // The page closes and opens again while the rename is on its way.
    resetRename();
    release();
    expect(await first).toBe(false);
    expect(renaming.open).toBe(false);
    expect(renaming.error).toBeNull();
    expect(renaming.saving).toBe(false);
  });

  it("the page opening closes a field left open", () => {
    startRename();
    renaming.error = "Give this Mac a name.";
    resetRename();
    expect(renaming.open).toBe(false);
    expect(renaming.error).toBeNull();
  });
});

describe("renaming another machine", () => {
  it("opens the field on that machine's row with its name", () => {
    startRename("d-lab", "lab");
    expect(renamingOn("d-lab")).toBe(true);
    expect(renamingOn(null)).toBe(false);
    expect(renaming.draft).toBe("lab");
  });

  it("sends the name with the machine's id, leaves this machine's name and reads the machines again", async () => {
    startRename("d-lab", "lab");
    renaming.draft = " Lab box ";
    expect(await keepRename("machine")).toBe(true);
    expect(fake.calls).toEqual(["d-lab: Lab box"]);
    expect(renaming.open).toBe(false);
    expect(chordAccount.machines?.find((machine) => machine.id === "d-lab")?.label).toBe("Lab box");
    expect(chordAccount.overview.machineName).toBe("Ada's MacBook Pro");
    expect(fake.relayReads).toBe(1);
  });

  it("closes without sending when the name is the one it opened with, even where it is this machine's", async () => {
    startRename("d-lab", "Ada's MacBook Pro");
    expect(await keepRename("machine")).toBe(true);
    expect(fake.calls).toEqual([]);

    startRename("d-lab", "Ada's MacBook Pro");
    renaming.draft = "lab";
    await leaveRename("machine");
    expect(fake.calls).toEqual(["d-lab: lab"]);
  });

  it("says why a machine gone from the account was not renamed", async () => {
    fake.fails = "that machine is no longer in the account";
    startRename("d-lab", "lab");
    renaming.draft = "Lab box";
    expect(await keepRename("machine")).toBe(false);
    expect(renaming.error).toBe("The name didn't change: that machine is no longer in the account.");
    expect(renamingOn("d-lab")).toBe(true);
  });

  it("refuses an empty name worded for another machine", async () => {
    startRename("d-lab", "lab");
    renaming.draft = "";
    expect(await keepRename("machine")).toBe(false);
    expect(renaming.error).toBe("Give this machine a name.");
  });
});

describe("a rename that ends after another field opened", () => {
  it("says a name not taken on its own machine's row, leaving the field opened since", async () => {
    let release = () => {};
    fake.wait = new Promise((resolve) => (release = resolve));
    fake.fails = "too many renames, try again later";
    startRename("d-lab", "lab");
    renaming.draft = "Lab box";
    const first = keepRename("machine");
    startRename();
    renaming.draft = "Home Mac";
    release();
    expect(await first).toBe(false);
    expect(failedOn("d-lab")).toBe("The name didn't change: too many renames, try again later.");
    expect(failedOn(null)).toBeNull();
    expect(renamingOn(null)).toBe(true);
    expect(renaming.error).toBeNull();
    expect(renaming.saving).toBe(false);
    expect(renaming.draft).toBe("Home Mac");
    // Its own field opening again puts the reason away.
    startRename("d-lab", "lab");
    expect(failedOn("d-lab")).toBeNull();
  });

  it("leaves the field opened since open, and says it did not close its own", async () => {
    let release = () => {};
    fake.wait = new Promise((resolve) => (release = resolve));
    startRename("d-lab", "lab");
    renaming.draft = "Lab box";
    const first = keepRename("machine");
    startRename();
    expect(renaming.saving).toBe(false);
    release();
    expect(await first).toBe(false);
    expect(renamingOn(null)).toBe(true);
    expect(chordAccount.machines?.find((machine) => machine.id === "d-lab")?.label).toBe("Lab box");
  });

  it("says nothing on a row once the page opened again", async () => {
    let release = () => {};
    fake.wait = new Promise((resolve) => (release = resolve));
    fake.fails = "offline";
    startRename("d-lab", "lab");
    renaming.draft = "Lab box";
    const first = keepRename("machine");
    resetRename();
    release();
    await first;
    expect(failedOn("d-lab")).toBeNull();
  });
});

describe("a rename that fails after a later one of the same machine was taken", () => {
  it("says nothing on its row", async () => {
    let release = () => {};
    fake.wait = new Promise((resolve) => (release = resolve));
    startRename("d-lab", "lab");
    renaming.draft = "Lab one";
    const first = keepRename("machine");
    startRename();
    startRename("d-lab", "lab");
    fake.wait = null;
    renaming.draft = "Lab two";
    expect(await keepRename("machine")).toBe(true);
    fake.fails = "offline";
    release();
    expect(await first).toBe(false);
    expect(failedOn("d-lab")).toBeNull();
  });
});

describe("a field whose row leaves the list", () => {
  it("closes without sending, and stays open while its row is listed", async () => {
    startRename("d-lab", "lab");
    renaming.draft = "Lab bo";
    closeUnlisted(["d-other", "d-lab"], true);
    expect(renaming.open).toBe(true);
    closeUnlisted(["d-other"], true);
    expect(renaming.open).toBe(false);
    await leaveRename("machine");
    expect(fake.calls).toEqual([]);
  });

  it("closes this machine's once it is not drawn", () => {
    startRename();
    closeUnlisted([], true);
    expect(renaming.open).toBe(true);
    closeUnlisted([], false);
    expect(renaming.open).toBe(false);
  });
});

describe("a field whose row went away", () => {
  it("closes and sends nothing", async () => {
    startRename("d-lab", "lab");
    renaming.draft = "Lab bo";
    await leaveRename("machine", true);
    expect(fake.calls).toEqual([]);
    expect(renaming.open).toBe(false);
  });
});

describe("a rename the account took whose machines were not read after", () => {
  it("names the machine by it here and closes the field", async () => {
    fake.unlisted = true;
    startRename("d-lab", "lab");
    renaming.draft = "Lab box";
    expect(await keepRename("machine")).toBe(true);
    expect(renaming.error).toBeNull();
    expect(renaming.open).toBe(false);
    expect(chordAccount.machines?.find((machine) => machine.id === "d-lab")?.label).toBe("Lab box");
    expect(chordAccount.machines?.find((machine) => machine.current)?.label).toBe("Ada's MacBook Pro");
  });
});
