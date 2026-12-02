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
  answerChange,
  forgetAnswered,
  lookAtWaiting,
  offerTold,
  unoffered,
  waitingRows,
  chooseJoining,
  joiningPages,
  joiningShown,
  openJoining,
  thisMachineName,
  accountWanted,
  countWords,
  reopenChange,
} from "$lib/chordAccount.svelte";
import { settings } from "$lib/settings.svelte";

const NOW = Date.UTC(2026, 11, 2, 12, 0, 0);

/** The core stamps every overview it tells with a higher number. */
let seq = 0;
function told(overview: AccountOverview): AccountOverview {
  return { ...overview, seq: ++seq };
}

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
    accountOverview: async () => told(fake.overview),
    onAccountChanged: async (handler: (overview: AccountOverview) => void) => {
      fake.handler = handler;
      return () => (fake.handler = null);
    },
    accountSignIn: async () => {
      if (fake.failing) throw new Error("the browser did not come back");
      fake.overview = signedIn();
      return told(fake.overview);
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
      return told({ ...fake.overview, switches: { ...fake.overview.switches, [part]: on } });
    },
    accountChoose: async (side: string, kept: unknown[]) => {
      fake.calls.push(["choose", side, kept]);
      if (fake.failing) throw new Error("the account moved on");
      fake.overview = { ...fake.overview, sync: { state: "running" } };
      return told(fake.overview);
    },
    accountApprove: async (kind: string, id: string, digest: string) => {
      const applied = fake.overview.waiting.some((item) => item.digest === digest);
      return { applied, overview: answered("approve", kind, id, digest) };
    },
    accountDecline: async (kind: string, id: string, digest: string) => answered("decline", kind, id, digest),
    accountReopen: async (kind: string, id: string, digest: string) => {
      fake.calls.push(["reopen", kind, id, digest]);
      if (fake.failing) throw new Error("no answer to take back");
      return told(fake.overview);
    },
  }),
}));

/** The core's answer to a change: the overview without it. */
function answered(call: string, kind: string, id: string, digest: string): AccountOverview {
  fake.calls.push([call, kind, id, digest]);
  if (fake.failing) throw new Error("the record moved on");
  fake.overview = { ...fake.overview, waiting: fake.overview.waiting.filter((item) => item.kind !== kind || item.id !== id) };
  return told(fake.overview);
}

function signedIn(fields: Partial<AccountOverview> = {}): AccountOverview {
  return {
    ...SIGNED_OUT,
    seq: ++seq,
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

  it("keeps the newer overview whichever way it came", () => {
    const newer = signedIn({ login: "newer" });
    const older = { ...signedIn({ login: "older" }), seq: newer.seq - 1 };
    expect(adoptOverview(newer)).toBe(true);
    expect(adoptOverview(older)).toBe(false);
    expect(chordAccount.overview.login).toBe("newer");
  });

  it("follows nothing in a build that does not show the account", () => {
    expect(accountWanted({ DEV: false })).toBe(false);
    expect(accountWanted({ DEV: false, VITE_CHORD_ACCOUNT: "0" })).toBe(false);
    expect(accountWanted({ DEV: false, VITE_CHORD_ACCOUNT: "1" })).toBe(true);
    expect(accountWanted({ DEV: true })).toBe(true);
  });

  it("forgets the machines once signed out", () => {
    adoptOverview(signedIn());
    chordAccount.machines = [];
    adoptOverview(told(SIGNED_OUT));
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

  it("says nothing of the account until the core read the keychain", () => {
    expect(said(chordAccount.overview, NOW)).toMatchObject({ state: "loading", words: null, icon: "none" });
  });

  it("says a machine with no keychain cannot hold the account", () => {
    expect(said({ ...SIGNED_OUT, noKeychain: true }, NOW)).toMatchObject({
      state: "noKeychain",
      line: "This machine has no keychain Chord can use",
    });
  });

  it("says a sign-in under way over a signed-in account, with Cancel", () => {
    expect(said(signedIn({ signingIn: true }), NOW)).toMatchObject({ state: "signingIn", action: "cancel" });
  });

  it("words keys that could not be settled, and offline as offline", () => {
    expect(said(signedIn({ keys: "unknown", sync: { state: "off" }, keysError: "other" }), NOW)).toMatchObject({
      state: "trouble",
      line: "Syncing will try again",
    });
    const offline = said(signedIn({ keys: "unknown", sync: { state: "off" }, keysError: "offline" }), NOW);
    expect(offline).toMatchObject({ state: "offline", words: "Offline" });
    expect(offline.body).toMatch(/tries again when you are back online/);
  });

  it("keeps the count of changes waiting beside another state", () => {
    const one = { kind: "agent", id: "a", name: "a", from: null, fromLabel: "Mac mini", at: null, incoming: {}, here: null, changed: [], digest: "d" } as AccountWaiting;
    const overview = signedIn({ signInRanOut: true, waiting: [one] });
    expect(countWords(overview, said(overview, NOW))).toBe("1 to approve");
    const plain = signedIn({ waiting: [one] });
    expect(countWords(plain, said(plain, NOW))).toBeNull();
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
      expect(told.body).toContain("comes in a later version");
      expect(told.action).toBe("signOut");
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
    expect(chordAccount.error).toEqual({
      at: "signIn",
      text: "Signing in did not go through. The browser did not come back.",
    });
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

describe("the changes waiting for a yes", () => {
  const change = (id: string, fields: Partial<AccountWaiting> = {}): AccountWaiting => ({
    kind: "agent",
    id,
    name: id,
    from: null,
    fromLabel: "Mac mini",
    at: null,
    incoming: { title: id },
    here: null,
    changed: [],
    digest: `d-${id}`,
    ...fields,
  });

  beforeEach(() => {
    reset();
    localStorage.clear();
    fake.calls = [];
    fake.failing = false;
  });

  it("answers a change and keeps it where it stood until the settings close", async () => {
    fake.overview = signedIn({ waiting: [change("a"), change("b"), change("c")] });
    adoptOverview(fake.overview);
    await answerChange(change("b"), true);
    expect(fake.calls).toEqual([["approve", "agent", "b", "d-b"]]);
    expect(chordAccount.overview.waiting.map((item) => item.id)).toEqual(["a", "c"]);
    let rows = waitingRows(chordAccount.overview.waiting, chordAccount.answered);
    expect(rows.map((row) => [row.item.id, row.answered?.used ?? null])).toEqual([
      ["a", null],
      ["b", true],
      ["c", null],
    ]);
    await answerChange(change("a"), false);
    expect(fake.calls[1]).toEqual(["decline", "agent", "a", "d-a"]);
    rows = waitingRows(chordAccount.overview.waiting, chordAccount.answered);
    expect(rows.map((row) => [row.item.id, row.answered?.used ?? null])).toEqual([
      ["a", false],
      ["b", true],
      ["c", null],
    ]);
    forgetAnswered();
    expect(waitingRows(chordAccount.overview.waiting, chordAccount.answered).map((row) => row.item.id)).toEqual(["c"]);
  });

  it("says a yes that laid nothing, and takes an answer back", async () => {
    fake.overview = signedIn({ waiting: [change("a")] });
    adoptOverview(fake.overview);
    fake.overview = signedIn({ waiting: [] });
    await answerChange(change("a"), true);
    expect(chordAccount.answered[0]).toMatchObject({ used: true, applied: false });

    fake.overview = signedIn({ waiting: [change("b")] });
    adoptOverview(fake.overview);
    await answerChange(change("b"), false);
    const done = chordAccount.answered.find((answered) => answered.item.id === "b")!;
    fake.overview = signedIn({ waiting: [change("b")] });
    expect(await reopenChange(done)).toBe(true);
    expect(fake.calls.at(-1)).toEqual(["reopen", "agent", "b", "d-b"]);
    expect(chordAccount.answered.some((answered) => answered.item.id === "b")).toBe(false);
    expect(chordAccount.overview.waiting.map((item) => item.id)).toEqual(["b"]);
  });

  it("shows a change answered and waiting again as waiting", () => {
    const rows = waitingRows([change("a", { digest: "new" })], [{ item: change("a"), used: true, applied: true, at: 0 }]);
    expect(rows).toHaveLength(1);
    expect(rows[0].answered).toBeNull();
    expect(rows[0].item.digest).toBe("new");
  });

  it("keeps a change that could not be answered in the list, and says why", async () => {
    fake.overview = signedIn({ waiting: [change("a")] });
    adoptOverview(fake.overview);
    fake.failing = true;
    await answerChange(change("a"), true);
    expect(chordAccount.rowError).toEqual({
      key: "agent:a",
      text: "The change could not be used here. The record moved on.",
    });
    expect(chordAccount.error).toBeNull();
    expect(chordAccount.answered).toEqual([]);
    expect(chordAccount.answering).toBeNull();
  });

  it("offers each change once, and again for a new one", () => {
    adoptOverview(signedIn({ waiting: [change("a"), change("b")] }));
    expect(unoffered(chordAccount.overview).map((item) => item.id)).toEqual(["a", "b"]);
    offerTold();
    expect(unoffered(chordAccount.overview)).toEqual([]);
    expect(JSON.parse(localStorage.getItem("chord.account.offered")!)).toEqual(["d-a", "d-b"]);
    adoptOverview(signedIn({ waiting: [change("a"), change("c")] }));
    expect(unoffered(chordAccount.overview).map((item) => item.id)).toEqual(["c"]);
    lookAtWaiting();
    expect(unoffered(chordAccount.overview)).toEqual([]);
    expect(settings.open).toBe(true);
    expect(settings.chordAccount).toBe(true);
  });

  it("offers nothing signed out", () => {
    adoptOverview(told({ ...SIGNED_OUT, waiting: [change("a")] }));
    expect(unoffered(chordAccount.overview)).toEqual([]);
  });
});

describe("the joining choice", () => {
  const clash = { kind: "agent", id: "r", name: "Reviewer", here: {}, account: {} };

  beforeEach(() => {
    reset();
    fake.calls = [];
    fake.failing = false;
  });

  it("is a way out of the state that waits for it", () => {
    const told = said(signedIn({ sync: { state: "choosing", kinds: ["look"], clashes: [] } }), NOW);
    expect(told.state).toBe("choosing");
    expect(told.action).toBe("choose");
  });

  it("shows only the pages that apply", () => {
    expect(joiningPages(signedIn({ sync: { state: "choosing", kinds: ["look"], clashes: [clash] } }))).toEqual([
      "settings",
      "names",
    ]);
    expect(joiningPages(signedIn({ sync: { state: "choosing", kinds: [], clashes: [clash] } }))).toEqual(["names"]);
    expect(joiningPages(signedIn({ sync: { state: "choosing", kinds: ["prefs"], clashes: [] } }))).toEqual(["settings"]);
    expect(joiningPages(signedIn())).toEqual([]);
  });

  it("opens while the sync waits for it, and closes once answered", async () => {
    fake.overview = signedIn({ sync: { state: "choosing", kinds: ["look"], clashes: [clash] } });
    adoptOverview(fake.overview);
    expect(joiningShown(chordAccount.overview)).toBe(false);
    openJoining();
    expect(joiningShown(chordAccount.overview)).toBe(true);
    await chooseJoining("thisMachine", [{ kind: "agent", id: "r", keep: "both" }]);
    expect(fake.calls).toEqual([["choose", "thisMachine", [{ kind: "agent", id: "r", keep: "both" }]]]);
    expect(chordAccount.joining).toBe(false);
    expect(joiningShown(chordAccount.overview)).toBe(false);
  });

  it("stays open and says why when the choice did not go through", async () => {
    fake.overview = signedIn({ sync: { state: "choosing", kinds: ["look"], clashes: [] } });
    adoptOverview(fake.overview);
    openJoining();
    fake.failing = true;
    await chooseJoining("account", []);
    expect(chordAccount.joining).toBe(true);
    expect(chordAccount.joinError).toBe("the account moved on");
    expect(chordAccount.choosing).toBe(false);
  });

  it("names this machine as the core names it in the account", () => {
    expect(thisMachineName()).toBe("this machine");
    adoptOverview(signedIn({ machineName: "MacBook Air" }));
    expect(thisMachineName()).toBe("MacBook Air");
  });

  it("opens by itself once after a sign-in that ends in the choice", () => {
    adoptOverview(told(SIGNED_OUT));
    adoptOverview(signedIn({ sync: { state: "starting" } }));
    expect(chordAccount.joining).toBe(false);
    adoptOverview(signedIn({ sync: { state: "choosing", kinds: ["look"], clashes: [] } }));
    expect(chordAccount.joining).toBe(true);
    chordAccount.joining = false;
    adoptOverview(signedIn({ sync: { state: "choosing", kinds: ["look", "prefs"], clashes: [] } }));
    expect(chordAccount.joining).toBe(false);
  });

  it("does not open by itself for an account signed in before the window", () => {
    adoptOverview(signedIn({ sync: { state: "choosing", kinds: ["look"], clashes: [] } }));
    expect(chordAccount.joining).toBe(false);
  });
});
