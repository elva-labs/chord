import { beforeEach, describe, expect, it, vi } from "vitest";
import { SIGNED_OUT, type AccountMachine, type AccountOverview, type AccountWaiting } from "$lib/core";
import {
  adoptOverview,
  agoWords,
  askSignOut,
  cardLine,
  chordAccount,
  followChordAccount,
  initials,
  loadMachines,
  machineLine,
  newerParts,
  removeMachine,
  reset,
  said,
  setPart,
  signIn,
  signOut,
  waitingCount,
} from "$lib/chordAccount.svelte";
import { settings } from "$lib/settings.svelte";

const NOW = Date.UTC(2026, 11, 2, 12, 0, 0);

const fake = {
  overview: SIGNED_OUT as AccountOverview,
  handler: null as ((overview: AccountOverview) => void) | null,
  signOut: { outcome: "signedOut", removed: true, revoked: true } as unknown,
  machines: [] as AccountMachine[],
  failing: false,
  calls: [] as unknown[][],
};

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => ({
    accountOverview: async () => fake.overview,
    onAccountChanged: async (handler: (overview: AccountOverview) => void) => {
      fake.handler = handler;
      return () => (fake.handler = null);
    },
    accountSignIn: async () => {
      if (fake.failing) throw new Error("the browser did not come back");
      fake.overview = signedIn();
      return fake.overview;
    },
    accountSignOut: async () => {
      if ((fake.signOut as { outcome: string }).outcome === "signedOut") fake.overview = SIGNED_OUT;
      return fake.signOut;
    },
    accountMachines: async () => {
      if (fake.failing) throw new Error("offline");
      return fake.machines;
    },
    accountMachineRemove: async (id: string) => {
      fake.calls.push(["remove", id]);
      fake.machines = fake.machines.filter((machine) => machine.id !== id);
      return fake.machines;
    },
    accountSwitch: async (part: string, on: boolean) => {
      fake.calls.push(["switch", part, on]);
      return { ...fake.overview, switches: { ...fake.overview.switches, [part]: on } };
    },
  }),
}));

function signedIn(fields: Partial<AccountOverview> = {}): AccountOverview {
  return {
    ...SIGNED_OUT,
    signedIn: true,
    login: "maja-lind",
    picture: null,
    keys: "held",
    sync: { state: "running" },
    lastSynced: NOW - 2 * 60_000,
    ...fields,
  };
}

function waiting(id: string): AccountWaiting {
  return {
    kind: "agent",
    id,
    name: id,
    from: null,
    fromLabel: "Mac mini",
    at: null,
    incoming: {},
    here: {},
    changed: [],
    digest: "d",
  };
}

beforeEach(() => {
  reset();
  fake.overview = SIGNED_OUT;
  fake.handler = null;
  fake.signOut = { outcome: "signedOut", removed: true, revoked: true };
  fake.machines = [];
  fake.failing = false;
  fake.calls = [];
  settings.open = false;
  settings.chordAccount = false;
});

describe("the account overview", () => {
  it("takes the core's overview and every one it tells after", async () => {
    fake.overview = signedIn();
    const stop = await followChordAccount();
    expect(chordAccount.overview.login).toBe("maja-lind");
    fake.handler?.(signedIn({ login: "other" }));
    expect(chordAccount.overview.login).toBe("other");
    stop();
    expect(fake.handler).toBeNull();
  });

  it("forgets the machines once signed out", () => {
    adoptOverview(signedIn());
    chordAccount.machines = [];
    adoptOverview(SIGNED_OUT);
    expect(chordAccount.machines).toBeNull();
  });
});

describe("what the mark and the pages say", () => {
  it("says nothing beside the mark while all is well", () => {
    const told = said(signedIn(), NOW);
    expect(told).toMatchObject({ state: "upToDate", tone: "none", words: null, icon: "check" });
    expect(cardLine(told)).toBe("Up to date, synced 2 min ago");
  });

  it("is signed out, and signing in, with no words", () => {
    expect(said(SIGNED_OUT, NOW)).toMatchObject({ state: "signedOut", words: null });
    expect(said({ ...SIGNED_OUT, signingIn: true }, NOW)).toMatchObject({ state: "signingIn", icon: "turning" });
  });

  it("turns while the first sync has not ended", () => {
    expect(said(signedIn({ lastSynced: null }), NOW)).toMatchObject({ state: "syncing", icon: "turning", words: null });
    expect(said(signedIn({ sync: { state: "starting" } }), NOW).state).toBe("syncing");
  });

  it("asks to sign in again in amber", () => {
    const told = said(signedIn({ signInRanOut: true }), NOW);
    expect(told).toMatchObject({ state: "signInAgain", tone: "warn", words: "Sign in again", action: "signInAgain" });
  });

  it("says offline quietly, with when it last synced", () => {
    const told = said(
      signedIn({ sync: { state: "waiting", until: NOW + 60_000, reason: "offline", error: "unreachable" } }),
      NOW,
    );
    expect(told).toMatchObject({ state: "offline", tone: "quiet", words: "Offline" });
    expect(told.meta).toMatch(/^Last synced /);
  });

  it("counts what waits for approval, in the accent", () => {
    const overview = signedIn({ waiting: [waiting("a"), waiting("b")] });
    expect(waitingCount(overview)).toBe(2);
    expect(said(overview, NOW)).toMatchObject({
      state: "approve",
      tone: "accent",
      words: "2 to approve",
      line: "2 changes wait for your approval",
      action: "review",
    });
    expect(said(signedIn({ waiting: [waiting("a")] }), NOW).line).toBe("1 change waits for your approval");
  });

  it("offers the update for a part a newer Chord saved", () => {
    const overview = signedIn({ newerKinds: ["agent", "workflow"] });
    expect(newerParts(overview)).toEqual(["agentsAndPreferences"]);
    expect(said(overview, NOW)).toMatchObject({
      state: "update",
      tone: "warn",
      words: "Update to sync",
      line: "Agents and preferences are paused",
      action: "update",
    });
    expect(newerParts(signedIn({ newerKinds: ["style"] }))).toEqual(["look"]);
    expect(said(signedIn({ newerKinds: ["theme"] }), NOW).line).toBe("Look is paused");
  });

  it("says a machine with no keys is not set up here yet", () => {
    for (const keys of ["notHere", "none", "gone"] as const) {
      const told = said(signedIn({ keys, sync: { state: "off" } }), NOW);
      expect(told).toMatchObject({ state: "notSetUp", tone: "quiet", words: "Not set up" });
      expect(told.body).toContain("not set up on this");
    }
  });

  it("says a removed machine, and a new key, are not syncing", () => {
    expect(said(signedIn({ sync: { state: "stopped", reason: "removed", error: "" } }), NOW)).toMatchObject({
      state: "removed",
      tone: "warn",
    });
    expect(said(signedIn({ newKeysWanted: 2 }), NOW)).toMatchObject({ state: "newKeys", words: "Not syncing" });
  });

  it("puts the sign-in before anything else to do", () => {
    const overview = signedIn({ signInRanOut: true, newerKinds: ["agent"], waiting: [waiting("a")] });
    expect(said(overview, NOW).state).toBe("signInAgain");
  });

  it("says a stop it has no words for, with the core's reason", () => {
    const told = said(signedIn({ sync: { state: "stopped", reason: "other", error: "disk full" } }), NOW);
    expect(told).toMatchObject({ state: "trouble", tone: "quiet", line: "Syncing stopped", body: "disk full" });
  });
});

describe("the words", () => {
  it("draws the login's initials", () => {
    expect(initials("maja-lind")).toBe("ML");
    expect(initials("majalind")).toBe("M");
    expect(initials(null)).toBe("");
  });

  it("says how long ago", () => {
    expect(agoWords(NOW - 20_000, NOW)).toBe("just now");
    expect(agoWords(NOW - 2 * 60_000, NOW)).toBe("2 min ago");
    expect(agoWords(NOW - 3 * 86_400_000, NOW)).toBe("3 days ago");
  });

  it("says a machine's platform, version and when it was last seen", () => {
    const machine: AccountMachine = {
      id: "m",
      label: "Mac mini",
      platform: "macos",
      version: "1.0.0",
      registered: 0,
      lastSeen: Math.floor((NOW - 3 * 86_400_000) / 1000),
      current: false,
    };
    expect(machineLine(machine, NOW)).toBe("macOS · Chord 1.0.0 · Last seen 3 days ago");
    expect(machineLine({ ...machine, current: true }, NOW)).toBe("macOS · Chord 1.0.0 · Active now");
    expect(machineLine({ ...machine, platform: "unknown" }, NOW)).toBe("Chord 1.0.0 · Last seen 3 days ago");
    const old = machineLine({ ...machine, lastSeen: Math.floor(Date.UTC(2026, 10, 12, 12) / 1000) }, NOW);
    expect(old).toMatch(/^macOS · Chord 1\.0\.0 · Last seen (12 November|November 12)$/);
  });
});

describe("the calls", () => {
  it("signs in and takes the answer, or keeps why it failed", async () => {
    await signIn();
    expect(chordAccount.overview.signedIn).toBe(true);
    reset();
    fake.failing = true;
    await signIn();
    expect(chordAccount.error).toBe("the browser did not come back");
  });

  it("opens the question on the Chord account tab", () => {
    askSignOut();
    expect(chordAccount.signOutAsked).toBe(true);
    expect(settings).toMatchObject({ open: true, chordAccount: true });
  });

  it("signs out, and keeps a refusal for a key kept nowhere else", async () => {
    adoptOverview(signedIn());
    chordAccount.signOutAsked = true;
    expect(await signOut()).toEqual({ outcome: "signedOut", removed: true, revoked: true });
    expect(chordAccount.overview.signedIn).toBe(false);
    expect(chordAccount.keyNotKept).toBe(false);

    adoptOverview(signedIn());
    fake.overview = signedIn();
    fake.signOut = { outcome: "keyNotKept" };
    await signOut();
    expect(chordAccount.keyNotKept).toBe(true);
    expect(chordAccount.overview.signedIn).toBe(true);
    expect(chordAccount.signOutAsked).toBe(false);
  });

  it("reads the machines and removes one", async () => {
    fake.machines = [
      { id: "a", label: "Here", platform: "macos", version: "1", registered: 0, lastSeen: 0, current: true },
      { id: "b", label: "There", platform: "linux", version: "1", registered: 0, lastSeen: 0, current: false },
    ];
    await loadMachines();
    expect(chordAccount.machines?.map((machine) => machine.id)).toEqual(["a", "b"]);
    await removeMachine("b");
    expect(fake.calls).toEqual([["remove", "b"]]);
    expect(chordAccount.machines?.map((machine) => machine.id)).toEqual(["a"]);
    fake.failing = true;
    await loadMachines();
    expect(chordAccount.machinesError).toBe("offline");
  });

  it("switches a part and takes the overview it answers", async () => {
    fake.overview = signedIn();
    adoptOverview(fake.overview);
    await setPart("look", false);
    expect(fake.calls).toEqual([["switch", "look", false]]);
    expect(chordAccount.overview.switches.look).toBe(false);
  });
});
