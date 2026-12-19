import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SIGNED_OUT, type AccountMachine, type AccountOverview, type AccountPhone, type AccountWaiting } from "$lib/core";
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
  accountProjectRows,
  clearProjectSyncError,
  isProjectSynced,
  newerParts,
  projectIdentityDisplay,
  projectIdentityKey,
  projectIdentityWhyCopy,
  removeMachine,
  addPhone,
  countMachines,
  hidePhone,
  leftWords,
  newKeyAfterPhone,
  otherMachinesName,
  phoneLine,
  phoneNotMe,
  phoneSaid,
  phonesToRemoveWith,
  startPhone,
  reset,
  said,
  setPart,
  setProjectSync,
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
  MASKED_KEY,
  addedWords,
  answerSaid,
  askSetUp,
  blockedWords,
  closeSetUp,
  codeDigits,
  copyKey,
  answerKeyAsk,
  cancelKeyAsk,
  failedWords,
  lookAtApprove,
  saveKey,
  codeWords,
  hideKey,
  joinWithKey,
  keyKept,
  leaveSetUp,
  leftOutWords,
  makeNewKey,
  newKeyGoesTo,
  newKeyLeavesOut,
  openSetUp,
  planNewKey,
  refusedWords,
  requestLine,
  setUpPage,
  setUpShown,
  showKey,
  startAgain,
  startPairing,
  takeOut,
  KEY_HIDES_MS,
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
  /** The ids whose removal goes unsigned, and those whose removal fails. */
  unsigned: [] as string[],
  removalFails: [] as string[],
  failing: false,
  calls: [] as unknown[][],
  /** The key the system's check gives, or null when it is cancelled. */
  key: "CHORD-TEST" as string | null,
  /** What typing a key answers: joined, or why it is refused. */
  join: "joined",
  plan: [] as unknown[],
  /** The machines making a new key finds instead, once. */
  changed: null as unknown[] | null,
  /** The computer's password, where the system cannot ask; null where it
      asks. */
  password: null as string | null,
  /** The system refuses every password given, as after three wrong. */
  refuses: false,
  /** What the system says as it checks a password. */
  said: null as { words: string; error: boolean } | null,
  /** Who listens for what the system says. */
  hearing: null as ((told: { words: string; error: boolean }) => void) | null,
  /** Optional deferred handler for `accountProjectSync`. */
  projectSyncHandler: null as
    | ((identity: { remote: string; subpath?: string | null }, name: string, on: boolean) => Promise<AccountOverview>)
    | null,
};

/** As the core: no password where one is needed, or the wrong one. */
function checkPassword(password: string | undefined) {
  if (fake.password === null) return;
  if (password === undefined) throw "needs-password";
  if (fake.said !== null) fake.hearing?.(fake.said);
  if (fake.refuses) throw "too many wrong passwords. Try again later";
  if (password !== fake.password) throw "wrong-password";
}

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    // Continuing another machine's session: nothing waits, nothing is elsewhere.
    accountContinueChecks: async () => {
      throw new Error("That session is not on another machine");
    },
    accountContinue: async () => ({ outcome: "refused", lines: [] }),
    accountContinueCancel: async () => {},
    onAccountContinueProgress: async () => () => {},
    accountContinueClaim: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueUndo: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueForget: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountTakeNewerWork: async () => {
      throw new Error("That session did not go on on another machine");
    },
    accountContinueWaiting: async () => [],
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
      if (fake.removalFails.includes(id)) throw new Error("offline");
      fake.machines = fake.machines.filter((machine) => machine.id !== id);
      return { machines: fake.machines, signed: !fake.unsigned.includes(id) };
    },
    accountPhoneStart: async () => {
      fake.calls.push(["phoneStart"]);
      if (fake.failing) throw new Error("the account service did not answer");
      fake.overview = signedIn({ phone: phone({ status: "open" }) });
      return told(fake.overview);
    },
    accountPhoneCancel: async (pairing: string) => {
      fake.calls.push(["phoneCancel", pairing]);
      fake.overview = signedIn({ phone: null });
      return told(fake.overview);
    },
    accountPhoneAdd: async (pairing: string, password?: string) => {
      fake.calls.push(["phoneAdd", pairing]);
      checkPassword(password);
      if (fake.key === null) return null;
      fake.overview = signedIn({ phone: phone({ status: "adding" }) });
      return told(fake.overview);
    },
    accountPhoneNotMe: async (pairing: string) => {
      fake.calls.push(["phoneNotMe", pairing]);
      fake.overview = signedIn({ phone: phone({ status: "notMe" }) });
      return told(fake.overview);
    },
    accountSwitch: async (part: string, on: boolean) => {
      fake.calls.push(["switch", part, on]);
      return told({ ...fake.overview, switches: { ...fake.overview.switches, [part]: on } });
    },
    accountProjectSync: async (
      identity: { remote: string; subpath?: string | null },
      name: string,
      on: boolean,
    ) => {
      fake.calls.push(["projectSync", identity, name, on]);
      if (fake.projectSyncHandler !== null) {
        return fake.projectSyncHandler(identity, name, on);
      }
      if (fake.failing) throw new Error("the sync state could not be saved");
      const sameId = (
        a: { remote: string; subpath?: string | null },
        b: { remote: string; subpath?: string | null },
      ) => a.remote === b.remote && (a.subpath ?? null) === (b.subpath ?? null);
      const existing = fake.overview.projects;
      const has = existing.some((project) => sameId(project.identity, identity));
      const next = has
        ? existing.map((project) => (sameId(project.identity, identity) ? { ...project, sync: on } : project))
        : on
          ? [
              ...existing,
              {
                id: `proj-${identity.remote}-${identity.subpath ?? ""}`,
                identity,
                display: projectIdentityDisplay(identity),
                name,
                sync: true,
                never: [],
              },
            ]
          : existing;
      fake.overview = { ...fake.overview, projects: next };
      return told(fake.overview);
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
    accountKeyShow: async (password?: string) => {
      fake.calls.push(password === undefined ? ["keyShow"] : ["keyShow", password]);
      checkPassword(password);
      if (fake.failing) throw new Error("the system did not answer");
      return fake.key;
    },
    accountKeyFirstShow: async (password?: string) => {
      fake.calls.push(password === undefined ? ["keyFirstShow"] : ["keyFirstShow", password]);
      checkPassword(password);
      return fake.overview.keyUnshown ? fake.key : null;
    },
    accountKeySave: async (first: boolean) => {
      fake.calls.push(["keySave", first]);
      return !first || fake.overview.keyUnshown;
    },
    accountKeyCopy: async (password?: string) => {
      fake.calls.push(password === undefined ? ["keyCopy"] : ["keyCopy", password]);
      checkPassword(password);
      if (fake.failing) throw new Error("the clipboard did not answer");
      return true;
    },
    onAccountKeySaid: async (handler: (told: { words: string; error: boolean }) => void) => {
      fake.hearing = handler;
      return () => {
        fake.hearing = null;
      };
    },
    accountKeyCopyEnd: async () => {
      fake.calls.push(["keyCopyEnd"]);
    },
    accountKeyKept: async () => {
      fake.calls.push(["keyKept"]);
      fake.overview = { ...fake.overview, keyUnshown: false };
      return told(fake.overview);
    },
    accountJoinKey: async (key: string) => {
      fake.calls.push(["joinKey", key]);
      if (fake.join !== "joined") return { result: "refused", why: fake.join };
      fake.overview = { ...fake.overview, keys: "held" };
      return { result: "joined", overview: told(fake.overview) };
    },
    accountPairStart: async () => {
      fake.calls.push(["pairStart"]);
      if (fake.failing) throw new Error("offline");
      fake.overview = { ...fake.overview, joining: { status: "waiting", code: "482 913", expires: NOW / 1000 + 600 } };
      return told(fake.overview);
    },
    accountPairCancel: async () => {
      fake.calls.push(["pairCancel"]);
      fake.overview = { ...fake.overview, joining: null };
      return told(fake.overview);
    },
    accountReset: async () => {
      fake.calls.push(["reset"]);
      fake.overview = { ...fake.overview, keys: "held", keyUnshown: true, joining: null };
      return told(fake.overview);
    },
    accountNewKeyPlan: async () => {
      fake.calls.push(["plan"]);
      return fake.plan;
    },
    accountNewKeyMake: async (takeOut: string[]) => {
      fake.calls.push(["make", takeOut]);
      if (fake.changed !== null) {
        const machines = fake.changed;
        fake.changed = null;
        return { result: "changed", machines };
      }
      fake.overview = { ...fake.overview, keyUnshown: true };
      return { result: "made", overview: told(fake.overview) };
    },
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
  fake.unsigned = [];
  fake.removalFails = [];
  fake.failing = false;
  fake.calls = [];
  fake.key = "CHORD-TEST";
  fake.join = "joined";
  fake.plan = [];
  fake.changed = null;
  fake.password = null;
  fake.refuses = false;
  fake.said = null;
  fake.hearing = null;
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

  it("counts the things kept here that are gone from the account", () => {
    const kept = { kind: "theme", id: "t", name: "Dusk", at: NOW };
    const overview = signedIn({ kept: [kept] });
    expect(waitingCount(overview)).toBe(1);
    expect(said(overview, NOW)).toMatchObject({
      state: "approve",
      words: "1 to answer",
      line: "1 thing waits for your answer",
      body: "Something you have here is gone from your account. Remove it here too, or write it back.",
    });
    const both = signedIn({ waiting: [waiting("a")], kept: [kept, { ...kept, id: "u" }] });
    expect(said(both, NOW)).toMatchObject({ words: "3 to answer", line: "3 things wait for your answer" });
    expect(said(both, NOW).body).toContain("gone from your account");
    expect(said(both, NOW).body).toContain("until you approve");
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
    expect(newerParts(signedIn({ newerKinds: ["project"] }))).toEqual(["sessions"]);
    expect(said(signedIn({ newerKinds: ["theme"] }), NOW).line).toBe("Look is paused");
  });

  it("says a machine joining is not set up here yet, and offers to set it up", () => {
    const told = said(signedIn({ keys: "notHere", sync: { state: "off" } }), NOW);
    expect(told).toMatchObject({ state: "notSetUp", tone: "quiet", words: "Not set up", action: "setUp" });
    expect(told.body).toContain("not set up on this one yet");
    expect(told.body).toContain("enter your account key");
    const keysNotHeld = said(signedIn({ keys: "unknown", sync: { state: "stopped", reason: "keysNotHeld", error: "" } }), NOW);
    expect(keysNotHeld.action).toBe("setUp");
  });

  it("says the first machine is setting itself up, and an account started again elsewhere", () => {
    expect(said(signedIn({ keys: "none", sync: { state: "off" } }), NOW)).toMatchObject({
      state: "settingUp",
      words: null,
      icon: "turning",
    });
    expect(said(signedIn({ keys: "none", keysError: "offline", sync: { state: "off" } }), NOW).state).toBe("offline");
    const gone = said(signedIn({ keys: "gone", sync: { state: "off" } }), NOW);
    expect(gone).toMatchObject({ state: "notSetUp", action: "signOut" });
    expect(gone.body).toContain("started again on another machine");
  });

  it("asks for the key made here to be saved", () => {
    expect(said(signedIn({ keyUnshown: true }), NOW)).toMatchObject({
      state: "saveKey",
      tone: "warn",
      words: "Save your key",
      action: "saveKey",
    });
  });

  it("puts a machine asking to join before anything else", () => {
    const request = { pairing: "p1", platform: "macos", version: "1.0.0", created: NOW / 1000, expires: NOW / 1000 + 600 };
    expect(said(signedIn({ signInRanOut: true, requests: [request] }), NOW)).toMatchObject({
      state: "request",
      tone: "accent",
      words: "A machine asks to join",
    });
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
    expect(chordAccount.removedUnsigned).toEqual([]);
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

describe("setting this machine up", () => {
  const joining = (status: "waiting" | "joining" | "mismatch" | "declined" | "expired" | "failed") => ({
    status,
    code: status === "waiting" ? "482 913" : null,
    expires: NOW / 1000 + 600,
  });

  it("chooses the page the overview and the asks call for", () => {
    const notHere = signedIn({ keys: "notHere", sync: { state: "off" } });
    expect(setUpPage(notHere, null, false, NOW)).toBe("approve");
    expect(setUpPage({ ...notHere, joining: joining("waiting") }, null, false, NOW)).toBe("approve");
    expect(setUpPage({ ...notHere, joining: joining("mismatch") }, null, false, NOW)).toBe("mismatch");
    expect(setUpPage({ ...notHere, joining: joining("expired") }, null, false, NOW)).toBe("expired");
    expect(setUpPage({ ...notHere, joining: joining("joining") }, null, false, NOW)).toBe("approve");
    expect(setUpPage({ ...notHere, joining: joining("failed") }, null, false, NOW)).toBe("failed");
    expect(setUpPage({ ...notHere, joining: joining("declined") }, null, false, NOW)).toBe("declined");
    expect(setUpPage({ ...notHere, pairingBlockedUntil: NOW / 1000 + 60 }, null, false, NOW)).toBe("blocked");
    expect(setUpPage({ ...notHere, pairingBlockedUntil: NOW / 1000 - 60 }, null, false, NOW)).toBe("approve");
    expect(setUpPage(notHere, "key", false, NOW)).toBe("enterKey");
    expect(setUpPage(notHere, "reset", false, NOW)).toBe("reset");
    // A key made here waits to be saved before anything else.
    expect(setUpPage(signedIn({ keyUnshown: true }), "key", false, NOW)).toBe("saveKey");
    // Set up, nothing is left; signed out, only a decline is said.
    expect(setUpPage(signedIn(), null, false, NOW)).toBeNull();
    expect(setUpPage(told(SIGNED_OUT), null, false, NOW)).toBeNull();
    expect(setUpPage(told(SIGNED_OUT), null, true, NOW)).toBe("declined");
  });

  it("opens by itself once after a sign-in that ends without the keys", () => {
    adoptOverview(told(SIGNED_OUT));
    adoptOverview(signedIn({ keys: "unknown", sync: { state: "off" } }));
    expect(chordAccount.setUp).toBe(false);
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" } }));
    expect(chordAccount.setUp).toBe(true);
    closeSetUp();
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" }, lastSynced: 1 }));
    expect(chordAccount.setUp).toBe(false);
  });

  it("opens by itself for the key the first machine made", () => {
    adoptOverview(told(SIGNED_OUT));
    adoptOverview(signedIn({ keys: "none", sync: { state: "off" } }));
    expect(chordAccount.setUp).toBe(false);
    adoptOverview(signedIn({ keyUnshown: true }));
    expect(chordAccount.setUp).toBe(true);
    expect(setUpShown(chordAccount.overview, NOW)).toBe(true);
  });

  it("does not open by itself for an account signed in before the window", () => {
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" } }));
    expect(chordAccount.setUp).toBe(false);
  });

  it("closes once a pairing joined, and lets the joining choice open", () => {
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" }, joining: joining("waiting") }));
    openSetUp();
    adoptOverview(signedIn({ keys: "held", sync: { state: "starting" } }));
    expect(chordAccount.setUp).toBe(false);
    adoptOverview(signedIn({ sync: { state: "choosing", kinds: ["look"], clashes: [] } }));
    expect(chordAccount.joining).toBe(true);
  });

  it("keeps a decline said past the sign-out that follows it", () => {
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" } }));
    openSetUp();
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" }, joining: joining("declined") }));
    adoptOverview(told(SIGNED_OUT));
    expect(chordAccount.declined).toBe(true);
    expect(setUpShown(chordAccount.overview, NOW)).toBe(true);
    closeSetUp();
    expect(setUpShown(chordAccount.overview, NOW)).toBe(false);
  });

  it("starts and cancels a pairing", async () => {
    fake.overview = signedIn({ keys: "notHere", sync: { state: "off" } });
    adoptOverview(told(fake.overview));
    openSetUp();
    await startPairing();
    expect(chordAccount.overview.joining?.code).toBe("482 913");
    await leaveSetUp();
    expect(chordAccount.setUp).toBe(false);
    expect(chordAccount.overview.joining).toBeNull();
    expect(fake.calls).toEqual([["pairStart"], ["pairCancel"]]);
  });

  it("starts a pairing by itself on the first look since signing in only", async () => {
    fake.overview = signedIn({ keys: "notHere", sync: { state: "off" } });
    adoptOverview(told(fake.overview));
    openSetUp();
    expect(await lookAtApprove()).toBe(true);
    await leaveSetUp();
    openSetUp();
    expect(await lookAtApprove()).toBe(false);
    expect(fake.calls).toEqual([["pairStart"], ["pairCancel"]]);
    // Signing in again looks afresh.
    adoptOverview(told(SIGNED_OUT));
    fake.overview = signedIn({ keys: "notHere", sync: { state: "off" } });
    adoptOverview(told(fake.overview));
    expect(await lookAtApprove()).toBe(true);
  });

  it("says why joining stopped after the code was taken", () => {
    expect(failedWords("join", "keys pending")).toBe("This machine could not finish joining your account. Keys pending.");
    expect(failedWords("join", "")).toBe("This machine could not finish joining your account. Try again.");
  });

  it("says a pairing that could not start in the dialog", async () => {
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" } }));
    fake.failing = true;
    await startPairing();
    expect(chordAccount.setUpError).toBe("It did not go through. Chord could not reach your account. Try again once you are online.");
    expect(chordAccount.setUpBusy).toBe(false);
  });

  it("joins with a key typed, and says why one is refused", async () => {
    fake.overview = signedIn({ keys: "notHere", sync: { state: "off" }, joining: joining("waiting") });
    adoptOverview(told(fake.overview));
    openSetUp();
    askSetUp("key");
    fake.join = "checksum";
    await joinWithKey("CHORD-WRONG");
    expect(chordAccount.keyRefused).toBe("checksum");
    expect(chordAccount.setUp).toBe(true);
    fake.join = "joined";
    await joinWithKey("CHORD-RIGHT");
    expect(chordAccount.setUp).toBe(false);
    expect(chordAccount.overview.keys).toBe("held");
    expect(chordAccount.joinAfterSignIn).toBe(true);
    // The pairing still under way ends with it.
    expect(fake.calls).toEqual([["joinKey", "CHORD-WRONG"], ["joinKey", "CHORD-RIGHT"], ["pairCancel"]]);
  });

  it("starts the account again, then asks for the new key to be saved", async () => {
    fake.overview = signedIn({ keys: "notHere", sync: { state: "off" } });
    adoptOverview(told(fake.overview));
    openSetUp();
    askSetUp("reset");
    await startAgain();
    expect(chordAccount.setUpAsk).toBeNull();
    expect(setUpPage(chordAccount.overview, chordAccount.setUpAsk, false, NOW)).toBe("saveKey");
    await keyKept();
    expect(chordAccount.setUp).toBe(false);
    expect(chordAccount.overview.keyUnshown).toBe(false);
  });
});

describe("the account key", () => {
  it("is shown once the system's check passed, and hides itself after a minute", async () => {
    vi.useFakeTimers();
    try {
      expect(await showKey()).toBe(true);
      expect(chordAccount.shownKey).toBe("CHORD-TEST");
      vi.advanceTimersByTime(KEY_HIDES_MS - 1);
      expect(chordAccount.shownKey).toBe("CHORD-TEST");
      vi.advanceTimersByTime(1);
      expect(chordAccount.shownKey).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("stays hidden when the check is cancelled, and says a check that failed", async () => {
    fake.key = null;
    expect(await showKey()).toBe(false);
    expect(chordAccount.shownKey).toBeNull();
    fake.failing = true;
    expect(await showKey()).toBe(false);
    expect(chordAccount.keyError).toBe("The key could not be shown. The system did not answer.");
  });

  it("asks for the computer's password where the system cannot, until a right one or a cancel", async () => {
    fake.password = "hunter2";
    const shown = showKey();
    await vi.waitFor(() =>
      expect(chordAccount.keyAsk).toEqual({ action: "show", first: false, busy: false, wrong: false, said: null, alert: null }),
    );
    answerKeyAsk("wrong");
    expect(chordAccount.keyAsk?.busy).toBe(true);
    await vi.waitFor(() => expect(chordAccount.keyAsk?.wrong).toBe(true));
    expect(chordAccount.shownKey).toBeNull();
    answerKeyAsk("hunter2");
    expect(await shown).toBe(true);
    expect(chordAccount.keyAsk).toBeNull();
    expect(chordAccount.shownKey).toBe("CHORD-TEST");
    hideKey();

    const cancelled = showKey();
    await vi.waitFor(() => expect(chordAccount.keyAsk).not.toBeNull());
    cancelKeyAsk();
    expect(await cancelled).toBe(false);
    expect(chordAccount.keyAsk).toBeNull();
    expect(chordAccount.shownKey).toBeNull();
    expect(chordAccount.keyError).toBeNull();
    expect(fake.calls).toEqual([["keyShow"], ["keyShow", "wrong"], ["keyShow", "hunter2"], ["keyShow"]]);
  });

  it("keeps what the system said in the ask, and closes it when the system refuses", async () => {
    fake.password = "hunter2";
    fake.said = { words: "Place your finger on the reader", error: false };
    const shown = showKey();
    await vi.waitFor(() => expect(chordAccount.keyAsk).not.toBeNull());
    answerKeyAsk("wrong");
    await vi.waitFor(() => expect(chordAccount.keyAsk?.wrong).toBe(true));
    expect(chordAccount.keyAsk?.said).toBe("Place your finger on the reader");
    expect(chordAccount.keyAsk?.alert).toBeNull();
    expect(fake.hearing).toBeNull();

    // An error the system says stands for the wrong-password line.
    fake.said = { words: "The account is locked due to 3 failed logins.", error: true };
    answerKeyAsk("wrong");
    await vi.waitFor(() => expect(chordAccount.keyAsk?.busy).toBe(false));
    expect(chordAccount.keyAsk?.alert).toBe("The account is locked due to 3 failed logins.");
    expect(chordAccount.keyAsk?.said).toBeNull();

    fake.refuses = true;
    answerKeyAsk("hunter2");
    expect(chordAccount.keyAsk?.said).toBeNull();
    expect(await shown).toBe(false);
    expect(chordAccount.keyAsk).toBeNull();
    expect(chordAccount.shownKey).toBeNull();
    expect(chordAccount.keyError).toBe(
      "The key could not be shown. Too many wrong passwords. Try again later.",
    );
  });

  it("leaves Copied as it was when the password ask for a copy is cancelled", async () => {
    await showKey();
    fake.password = "hunter2";
    const copied = copyKey();
    await vi.waitFor(() => expect(chordAccount.keyAsk?.action).toBe("copy"));
    expect(chordAccount.keyCopied).toBe(false);
    cancelKeyAsk();
    await copied;
    expect(chordAccount.keyCopied).toBe(false);
    expect(chordAccount.keyError).toBeNull();
    hideKey();
  });

  it("cancels the dialog's password ask as the dialog closes", async () => {
    fake.password = "hunter2";
    fake.overview = { ...fake.overview, keyUnshown: true };
    const shown = showKey(true);
    await vi.waitFor(() => expect(chordAccount.keyAsk?.first).toBe(true));
    closeSetUp();
    expect(await shown).toBe(false);
    expect(chordAccount.keyAsk).toBeNull();
  });

  it("hides on asking", async () => {
    await showKey();
    hideKey();
    expect(chordAccount.shownKey).toBeNull();
  });

  it("shows and saves the key made here through the calls the core holds to the once", async () => {
    fake.overview = signedIn({ keyUnshown: true });
    adoptOverview(told(fake.overview));
    expect(await showKey(true)).toBe(true);
    expect(await saveKey(true)).toBe(true);
    await keyKept();
    expect(await showKey(true)).toBe(false);
    expect(await saveKey(true)).toBe(false);
    expect(await saveKey()).toBe(true);
    expect(fake.calls).toEqual([
      ["keyFirstShow"],
      ["keySave", true],
      ["keyKept"],
      ["keyFirstShow"],
      ["keySave", true],
      ["keySave", false],
    ]);
  });

  it("still takes a key copied before off the clipboard when a later copy fails", async () => {
    await showKey();
    await copyKey();
    fake.failing = true;
    await copyKey();
    expect(chordAccount.keyCopied).toBe(true);
    expect(chordAccount.keyError).not.toBeNull();
    hideKey();
    expect(fake.calls).toEqual([["keyShow"], ["keyCopy"], ["keyCopy"], ["keyCopyEnd"]]);
  });

  it("takes a copied key off the clipboard as it hides, and only one copied", async () => {
    vi.useFakeTimers();
    try {
      await showKey();
      hideKey();
      expect(fake.calls).toEqual([["keyShow"]]);
      await showKey();
      await copyKey();
      expect(chordAccount.keyCopied).toBe(true);
      vi.advanceTimersByTime(KEY_HIDES_MS);
      expect(chordAccount.keyCopied).toBe(false);
      expect(fake.calls).toEqual([["keyShow"], ["keyShow"], ["keyCopy"], ["keyCopyEnd"]]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("is masked as a key's groups of dots", () => {
    expect(MASKED_KEY).toBe("CHORD-····-····-····-····-····-····-····");
  });
});

describe("making a new key", () => {
  const machine = (id: string, fields: Record<string, unknown> = {}) => ({
    id,
    label: id,
    added: NOW / 1000,
    current: false,
    leftOut: null,
    ...fields,
  });

  it("lists the machines, this one first, and those left out with why", async () => {
    fake.plan = [machine("mini"), machine("studio", { current: true }), machine("old", { leftOut: "removed" })];
    await planNewKey();
    const flow = chordAccount.newKey!;
    expect(flow.stage).toBe("plan");
    expect(newKeyGoesTo(flow).map((m) => m.id)).toEqual(["studio", "mini"]);
    takeOut("mini", true);
    expect(newKeyGoesTo(chordAccount.newKey!).map((m) => m.id)).toEqual(["studio"]);
    expect(newKeyLeavesOut(chordAccount.newKey!).map(({ machine, why }) => [machine.id, why])).toEqual([
      ["mini", "byUser"],
      ["old", "removed"],
    ]);
    takeOut("mini", false);
    expect(chordAccount.newKey!.takeOut).toEqual([]);
  });

  it("makes it for the machines kept, then shows it", async () => {
    fake.overview = signedIn();
    adoptOverview(told(fake.overview));
    fake.plan = [machine("studio", { current: true }), machine("mini")];
    await planNewKey();
    takeOut("mini", true);
    await makeNewKey();
    expect(fake.calls).toEqual([["plan"], ["make", ["mini"]], ["keyShow"]]);
    expect(chordAccount.newKey!.stage).toBe("done");
    expect(chordAccount.shownKey).toBe("CHORD-TEST");
    expect(chordAccount.overview.keyUnshown).toBe(true);
    await keyKept();
    expect(chordAccount.newKey).toBeNull();
    expect(chordAccount.shownKey).toBeNull();
  });

  it("shows the list again when the machines changed meanwhile", async () => {
    fake.overview = signedIn();
    adoptOverview(told(fake.overview));
    fake.plan = [machine("studio", { current: true }), machine("mini"), machine("air")];
    await planNewKey();
    takeOut("mini", true);
    takeOut("air", true);
    fake.changed = [machine("studio", { current: true }), machine("mini")];
    await makeNewKey();
    const flow = chordAccount.newKey!;
    expect(flow).toMatchObject({ stage: "plan", changed: true, takeOut: ["mini"] });
    expect(flow.machines.map((m) => m.id)).toEqual(["studio", "mini"]);
  });
});

/** A phone being added. */
function phone(fields: Partial<AccountPhone> = {}): AccountPhone {
  return {
    status: "request",
    pairing: "pair-1",
    code: null,
    qr: null,
    expires: NOW / 1000 + 272,
    name: "Pixel 9",
    platform: "android",
    version: "1.0.0",
    digits: "482 913",
    asked: NOW / 1000 - 5,
    device: null,
    suggestNewKey: false,
    error: null,
    ...fields,
  };
}

function device(id: string, platform: AccountMachine["platform"], fields: Partial<AccountMachine> = {}): AccountMachine {
  return { id, label: id, platform, version: "1.0.0", registered: 0, lastSeen: 0, current: false, ...fields };
}

describe("adding a phone", () => {
  it("shows a code, and hides it by its pairing", async () => {
    adoptOverview(told(signedIn()));
    await startPhone();
    expect(chordAccount.overview.phone?.status).toBe("open");
    await hidePhone();
    expect(chordAccount.overview.phone).toBeNull();
    expect(fake.calls).toEqual([["phoneStart"], ["phoneCancel", "pair-1"]]);
  });

  it("says why no code was made, until the next try", async () => {
    adoptOverview(told(signedIn()));
    fake.failing = true;
    await startPhone();
    expect(chordAccount.phoneError).toContain("The account service did not answer");
    expect(chordAccount.phoneBusy).toBeNull();
    fake.failing = false;
    await startPhone();
    expect(chordAccount.phoneError).toBeNull();
  });

  it("adds it once the check passed, and leaves it asking when the check was cancelled", async () => {
    adoptOverview(told(signedIn({ phone: phone() })));
    fake.key = null;
    await addPhone();
    expect(chordAccount.overview.phone?.status).toBe("request");
    expect(chordAccount.phoneError).toBeNull();
    fake.key = "CHORD-TEST";
    await addPhone();
    expect(chordAccount.overview.phone?.status).toBe("adding");
  });

  it("asks for the computer's password where the system cannot ask", async () => {
    adoptOverview(told(signedIn({ phone: phone() })));
    fake.password = "right";
    const adding = addPhone();
    await vi.waitFor(() => expect(chordAccount.keyAsk?.action).toBe("add"));
    answerKeyAsk("wrong");
    await vi.waitFor(() => expect(chordAccount.keyAsk?.wrong).toBe(true));
    expect(chordAccount.overview.phone?.status).toBe("request");
    answerKeyAsk("right");
    await adding;
    expect(chordAccount.keyAsk).toBeNull();
    expect(chordAccount.overview.phone?.status).toBe("adding");
  });

  it("puts the password ask away when the phone stops asking", async () => {
    adoptOverview(told(signedIn({ phone: phone() })));
    fake.password = "right";
    const adding = addPhone();
    await vi.waitFor(() => expect(chordAccount.keyAsk?.action).toBe("add"));
    adoptOverview(told(signedIn({ phone: phone({ status: "gone" }) })));
    await adding;
    expect(chordAccount.keyAsk).toBeNull();
    expect(chordAccount.overview.phone?.status).toBe("gone");
  });

  it("turns it away", async () => {
    adoptOverview(told(signedIn({ phone: phone() })));
    await phoneNotMe();
    expect(fake.calls).toEqual([["phoneNotMe", "pair-1"]]);
    expect(phoneSaid(chordAccount.overview.phone!)?.title).toBe("The phone was turned away");
  });

  it("reads the machines again once it is added", async () => {
    adoptOverview(told(signedIn({ phone: phone({ status: "adding" }) })));
    fake.machines = [device("pixel", "android")];
    adoptOverview(told(signedIn({ phone: phone({ status: "added" }) })));
    await vi.waitFor(() => expect(chordAccount.machines?.map((one) => one.id)).toEqual(["pixel"]));
  });

  it("puts how it ended away before the list for a new key opens", async () => {
    adoptOverview(told(signedIn({ phone: phone({ status: "unfinished", suggestNewKey: true }) })));
    await newKeyAfterPhone();
    expect(chordAccount.overview.phone).toBeNull();
    expect(chordAccount.newKey?.stage).toBe("plan");
  });

  it("says who asks, and how long a code has left", () => {
    expect(phoneLine(phone(), NOW)).toBe("Pixel 9 · Android · sent its key just now");
    expect(phoneLine(phone({ name: null, platform: "ios", asked: null }), NOW)).toBe("iOS");
    expect(leftWords(NOW / 1000 + 272, NOW)).toBe("4:32");
    expect(leftWords(NOW / 1000 + 5, NOW)).toBe("0:05");
    expect(leftWords(NOW / 1000 - 5, NOW)).toBe("0:00");
  });

  it("offers a new key only when the phone may have the old one", () => {
    for (const status of ["gone", "unfinished", "notMe", "failed"] as const) {
      expect(phoneSaid(phone({ status }))?.buttons).toEqual(["close"]);
      expect(phoneSaid(phone({ status, suggestNewKey: true }))?.buttons).toEqual(["later", "makeNewKey"]);
    }
    expect(phoneSaid(phone({ status: "failed", error: "the service said no." }))?.body).toBe("The service said no.");
    for (const status of ["open", "request", "expired", "unsupported"] as const)
      expect(phoneSaid(phone({ status }))).toBeNull();
  });

  it("is said on the mark while it asks", () => {
    expect(said(signedIn({ phone: phone() }), NOW)).toMatchObject({ state: "phone", words: "A phone asks to join" });
    expect(said(signedIn({ phone: phone({ status: "open" }) }), NOW).state).not.toBe("phone");
  });
});

describe("phones among the machines", () => {
  const here = device("here", "macos", { current: true });
  const mini = device("mini", "macos");

  it("are counted apart", () => {
    expect(countMachines([here])).toBe("1 machine");
    expect(countMachines([here, mini, device("p", "ios")])).toBe("2 machines, 1 phone");
    expect(countMachines([here, device("p", "ios"), device("q", "android")], " and ")).toBe("1 machine and 2 phones");
  });

  it("are no machine whose settings are in use elsewhere", () => {
    chordAccount.machines = [here, mini, device("p", "ios")];
    expect(otherMachinesName()).toBe("mini");
  });

  it("go with a machine when it added them, or nobody on the account did", () => {
    const all = [
      here,
      mini,
      device("by-mini", "ios", { addedBy: "mini" }),
      device("by-here", "ios", { addedBy: "here" }),
      device("by-gone", "android", { addedBy: "gone" }),
      device("by-unknown", "android", { addedBy: null }),
    ];
    expect(phonesToRemoveWith(mini, all).map((one) => one.id)).toEqual(["by-mini", "by-gone", "by-unknown"]);
    expect(phonesToRemoveWith(all[2], all)).toEqual([]);
  });

  it("are removed after the machine", async () => {
    fake.machines = [here, mini, device("p", "ios", { addedBy: "mini" })];
    await removeMachine("mini", ["p"]);
    expect(fake.calls).toEqual([
      ["remove", "mini"],
      ["remove", "p"],
    ]);
    expect(chordAccount.machines).toEqual([here]);
  });

  it("are each named when removed unsigned, whatever comes of the next", async () => {
    const [p, q] = [device("p", "ios"), device("q", "ios")];
    fake.machines = [here, mini, p, q];
    await loadMachines();
    fake.unsigned = ["mini"];
    await removeMachine("mini", ["p"]);
    expect(chordAccount.removedUnsigned).toEqual([mini]);

    // Neither one that fails nor a later removal takes them away.
    fake.machines = [here, mini, p, q];
    await loadMachines();
    fake.unsigned = ["p"];
    fake.removalFails = ["q"];
    await removeMachine("p", ["q"]);
    expect(chordAccount.machinesError).toBe("offline");
    expect(chordAccount.removedUnsigned).toEqual([mini, p]);

    // Removed again, with a signed statement.
    await removeMachine("mini");
    expect(chordAccount.removedUnsigned).toEqual([p]);
  });
});

describe("the words of setting up", () => {
  it("reads a code out in two groups of three", () => {
    expect(codeWords("482913")).toBe("482 913");
    expect(codeWords("482 913")).toBe("482 913");
    expect(codeWords("4829")).toBe("482 9");
    expect(codeWords("48")).toBe("48");
    expect(codeDigits("48a2 9137")).toBe("482913");
  });

  it("says until when pairing is blocked", () => {
    const until = new Date(2026, 11, 2, 15, 40).getTime() / 1000;
    const time = new Date(until * 1000)
      .toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
      .replace(/\s/g, "\u00a0");
    expect(blockedWords(until)).toBe(
      `For now this machine can join with your account key only. Approving from another machine works again after ${time}.`,
    );
  });

  it("says a machine asking to join by platform, version and when", () => {
    const request = { pairing: "p", platform: "macos", version: "1.0.0", created: NOW / 1000 - 30, expires: 0 };
    expect(requestLine(request, NOW)).toBe("macOS · Chord 1.0.0 · Asked just now");
    expect(requestLine({ ...request, platform: "unknown", version: "" }, NOW)).toBe("Asked just now");
  });

  it("says why a key was refused, and that nothing was sent for one mistyped", () => {
    expect(refusedWords("checksum")).toContain("Nothing was sent");
    expect(refusedWords("shape")).toContain("Nothing was sent");
    expect(refusedWords("wrongKey")).toBe("This key does not open your account. If you saved more than one, try another.");
  });

  it("says how an answer ended", () => {
    const answer = { pairing: "p", label: null, suggestNewKey: false };
    expect(answerSaid({ ...answer, state: "joined", label: "MacBook Air" }).title).toBe(
      "MacBook Air has joined your account",
    );
    expect(answerSaid({ ...answer, state: "joined" }).title).toBe("The machine has joined your account");
    expect(answerSaid({ ...answer, state: "waiting" })).toMatchObject({ icon: "turning", buttons: [] });
    expect(answerSaid({ ...answer, state: "mismatch" }).title).toBe("The code did not match");
    expect(answerSaid({ ...answer, state: "notMe" }).buttons).toEqual(["close", "openGitHub"]);
    expect(answerSaid({ ...answer, state: "notMe", suggestNewKey: true }).buttons).toEqual(["later", "makeNewKey"]);
    // Declined or run out after Approve here, the key may have gone.
    expect(answerSaid({ ...answer, state: "declined" })).toMatchObject({ buttons: ["later", "makeNewKey"] });
    expect(answerSaid({ ...answer, state: "declined" }).body).toContain("it may have your account key");
    expect(answerSaid({ ...answer, state: "expired" })).toMatchObject({ buttons: ["later", "makeNewKey"] });
    expect(answerSaid({ ...answer, state: "expired" }).body).toContain("it may have your account key");
  });

  it("says when a machine joined, from when the window saw it join", () => {
    const answer = { pairing: "p", state: "joined" as const, label: "MacBook Air", suggestNewKey: false };
    vi.useFakeTimers();
    try {
      adoptOverview(signedIn({ answers: [{ ...answer, state: "waiting" }] }));
      const seen = Date.now();
      adoptOverview(signedIn({ answers: [answer] }));
      expect(answerSaid(answer, seen).sub).toBe("Just now");
      adoptOverview(signedIn({ answers: [answer] }));
      expect(answerSaid(answer, seen + 5 * 60_000).sub).toBe("5 min ago");
    } finally {
      vi.useRealTimers();
    }
  });

  it("gives no time for an answer already joined when the window first saw it", () => {
    const answer = { pairing: "q", state: "joined" as const, label: "MacBook Air", suggestNewKey: false };
    adoptOverview(signedIn({ answers: [answer] }));
    expect(answerSaid(answer).sub).toBe("Approved on this machine");
    adoptOverview(signedIn({ answers: [answer] }));
    expect(answerSaid(answer, Date.now() + 5 * 60_000).sub).toBe("Approved on this machine");
  });

  it("says why a machine is left out, and when one was added", () => {
    expect(leftOutWords("certificate")).toBe("Its certificate does not verify");
    expect(leftOutWords("removed")).toBe("Removed from your account");
    expect(leftOutWords("removedUnverified")).toBe(
      "Removed from your account. This machine can't verify the removal.",
    );
    expect(addedWords(new Date(2026, 2, 2).getTime() / 1000, NOW)).toMatch(/^Added /);
    expect(addedWords(new Date(2024, 2, 2).getTime() / 1000, NOW)).toContain("2024");
  });
});

describe("project sync", () => {
  const chordId = { remote: "github.com/elva-labs/chord" };
  const webSubId = { remote: "github.com/elva-labs/chord", subpath: "apps/web" };

  it("switches a project on and off and reflects it in overview", async () => {
    fake.overview = signedIn();
    adoptOverview(told(fake.overview));
    expect(isProjectSynced(chordAccount.overview, chordId)).toBe(false);

    expect(await setProjectSync(chordId, "chord", true)).toBe(true);
    expect(fake.calls).toEqual([["projectSync", chordId, "chord", true]]);
    expect(isProjectSynced(chordAccount.overview, chordId)).toBe(true);
    expect(isProjectSynced(chordAccount.overview, webSubId)).toBe(false);

    expect(await setProjectSync(chordId, "chord", false)).toBe(true);
    expect(isProjectSynced(chordAccount.overview, chordId)).toBe(false);
  });

  it("records a project-specific error on failure and clears it on retry or dismissal", async () => {
    fake.overview = signedIn();
    adoptOverview(told(fake.overview));
    fake.failing = true;
    expect(await setProjectSync(chordId, "chord", true)).toBe(false);
    expect(chordAccount.projectSyncError).toEqual({
      key: projectIdentityKey(chordId),
      identity: chordId,
      name: "chord",
      wanted: true,
      text: "The switch did not change. The sync state could not be saved.",
    });
    expect(chordAccount.error).toEqual({
      at: "switch",
      text: "The switch did not change. The sync state could not be saved.",
    });

    clearProjectSyncError();
    expect(chordAccount.projectSyncError).toBeNull();

    // Failing again and retrying once recovered clears the error.
    expect(await setProjectSync(chordId, "chord", true)).toBe(false);
    expect(chordAccount.projectSyncError).not.toBeNull();
    fake.failing = false;
    expect(await setProjectSync(chordId, "chord", true)).toBe(true);
    expect(chordAccount.projectSyncError).toBeNull();
    expect(isProjectSynced(chordAccount.overview, chordId)).toBe(true);
  });

  it("ignores stale failures after dismissal or a newer attempt while still adopting completed writes", async () => {
    fake.overview = signedIn();
    adoptOverview(told(fake.overview));

    type Deferred = {
      resolve: (overview: AccountOverview) => void;
      reject: (error: Error) => void;
    };
    const pending: Deferred[] = [];
    fake.projectSyncHandler = () =>
      new Promise<AccountOverview>((resolve, reject) => {
        pending.push({ resolve, reject });
      });

    try {
      // 1. Deferred failure rejected after dismissal never resurfaces.
      const first = setProjectSync(chordId, "chord", true);
      expect(chordAccount.projectSyncPendingKey).toBe(projectIdentityKey(chordId));
      clearProjectSyncError();
      expect(chordAccount.projectSyncPendingKey).toBeNull();
      pending.shift()!.reject(new Error("stale failure after close"));
      expect(await first).toBe(false);
      expect(chordAccount.projectSyncError).toBeNull();
      expect(chordAccount.error).toBeNull();

      // 2. A write that actually completes after dismissal still updates overview.
      const completedAfterClose = setProjectSync(chordId, "chord", true);
      clearProjectSyncError();
      pending.shift()!.resolve(
        told(
          signedIn({
            projects: [
              { id: "p-1", identity: chordId, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] },
            ],
          }),
        ),
      );
      expect(await completedAfterClose).toBe(true);
      expect(isProjectSynced(chordAccount.overview, chordId)).toBe(true);
      expect(chordAccount.projectSyncError).toBeNull();

      // 3. Out-of-order pair: older request rejecting after a newer attempt
      // never overwrites the newer attempt's error or success.
      const older = setProjectSync(chordId, "chord", false);
      const newer = setProjectSync(chordId, "chord", true);
      const olderDeferred = pending.shift()!;
      const newerDeferred = pending.shift()!;

      newerDeferred.reject(new Error("newer failure"));
      expect(await newer).toBe(false);
      expect(chordAccount.projectSyncError?.text).toBe("The switch did not change. Newer failure.");

      olderDeferred.reject(new Error("older stale failure"));
      expect(await older).toBe(false);
      expect(chordAccount.projectSyncError?.text).toBe("The switch did not change. Newer failure.");

      // And an older rejection never clobbers a newer success either.
      const older2 = setProjectSync(chordId, "chord", false);
      const newer2 = setProjectSync(chordId, "chord", true);
      const older2Deferred = pending.shift()!;
      const newer2Deferred = pending.shift()!;

      newer2Deferred.resolve(
        told(
          signedIn({
            projects: [
              { id: "p-1", identity: chordId, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] },
            ],
          }),
        ),
      );
      expect(await newer2).toBe(true);
      expect(chordAccount.projectSyncError).toBeNull();

      older2Deferred.reject(new Error("stale rejection after success"));
      expect(await older2).toBe(false);
      expect(chordAccount.projectSyncError).toBeNull();
      expect(chordAccount.error).toBeNull();
    } finally {
      fake.projectSyncHandler = null;
    }
  });

  it("drops a pending request's feedback and pending state when the account changes", async () => {
    fake.overview = signedIn();
    adoptOverview(told(fake.overview));

    type Deferred = { resolve: (overview: AccountOverview) => void; reject: (error: Error) => void };
    const pending: Deferred[] = [];
    fake.projectSyncHandler = () =>
      new Promise<AccountOverview>((resolve, reject) => {
        pending.push({ resolve, reject });
      });

    try {
      // Sign-out then a different account signing in, with the request still open.
      const first = setProjectSync(chordId, "chord", true);
      expect(chordAccount.projectSyncPendingKey).toBe(projectIdentityKey(chordId));
      adoptOverview(told({ ...SIGNED_OUT, seq: ++seq }));
      expect(chordAccount.projectSyncPendingKey).toBeNull();
      pending.shift()!.reject(new Error("old account save failure"));
      expect(await first).toBe(false);
      adoptOverview(told(signedIn({ login: "someone-else" })));
      expect(chordAccount.projectSyncError).toBeNull();
      expect(chordAccount.projectSyncPendingKey).toBeNull();
      expect(chordAccount.error).toBeNull();

      // Switching straight to another account, without a signed-out overview.
      const second = setProjectSync(chordId, "chord", true);
      adoptOverview(told(signedIn({ login: "third-account" })));
      expect(chordAccount.projectSyncPendingKey).toBeNull();
      pending.shift()!.reject(new Error("second account failure"));
      expect(await second).toBe(false);
      expect(chordAccount.projectSyncError).toBeNull();
      expect(chordAccount.error).toBeNull();

      // A request made under the new account still reports its own failure.
      const third = setProjectSync(chordId, "chord", true);
      expect(chordAccount.projectSyncPendingKey).toBe(projectIdentityKey(chordId));
      pending.shift()!.reject(new Error("current failure"));
      expect(await third).toBe(false);
      expect(chordAccount.projectSyncError?.text).toBe("The switch did not change. Current failure.");
    } finally {
      fake.projectSyncHandler = null;
    }
  });

  it("merges open projects with account projects without duplicating shared identities or colliding subpaths", () => {
    const hashRemote = { remote: "git@host/~/team/repo%23apps/web" };
    const subpathProject = { remote: "git@host/~/team/repo", subpath: "apps/web" };
    const awayId = { remote: "github.com/acme/away" };
    const overview = signedIn({
      projects: [
        { id: "1", identity: chordId, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] },
        { id: "2", identity: awayId, display: "github.com/acme/away", name: "away", sync: true, never: [] },
        {
          id: "3",
          identity: subpathProject,
          display: "git@host/~/team/repo · apps/web",
          name: "web",
          sync: true,
          never: [],
        },
      ],
    });
    const rows = accountProjectRows(
      [
        { path: "/a/chord", name: "chord", repository: "/a/chord", isGit: true, identity: chordId, identityWhy: null },
        { path: "/b/chord-wt", name: "chord-wt", repository: "/b/chord-wt", isGit: true, identity: chordId, identityWhy: null },
        { path: "/a/repo-hash", name: "repo-hash", repository: "/a/repo-hash", isGit: true, identity: hashRemote, identityWhy: null },
        { path: "/a/scratch", name: "scratch", repository: null, isGit: false, identity: null, identityWhy: "noRemote" },
      ],
      overview,
    );
    expect(rows.map((row) => [row.name, row.display, row.sync, row.openHere])).toEqual([
      ["chord", "github.com/elva-labs/chord", true, true],
      ["repo-hash", "git@host/~/team/repo%23apps/web", false, true],
      ["scratch", null, false, true],
      ["away", "github.com/acme/away", true, false],
      ["web", "git@host/~/team/repo · apps/web", true, false],
    ]);
    expect(projectIdentityWhyCopy("noRemote").line).toBe("Add a git remote to sync.");
    expect(projectIdentityWhyCopy("multipleRemotes").line).toBe("Name one remote origin to sync.");
    expect(projectIdentityWhyCopy("localRemote").line).toBe("Point origin at a remote host to sync.");
    expect(projectIdentityWhyCopy("unsupportedRemotePath")).toEqual({
      line: "This remote path can't sync",
      tip: "Chord can't match this remote path safely across machines. A plain URL for the same repository will sync.",
    });
    expect(projectIdentityWhyCopy("unsupportedPath").line).toBe("Rename this folder to sync.");
  });
});
