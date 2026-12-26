import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import RemoteMachinesTab from "$lib/components/RemoteMachinesTab.svelte";
import ChordAccountTab from "$lib/components/ChordAccountTab.svelte";
import Settings from "$lib/components/Settings.svelte";
import { SIGNED_OUT, type AccountMachine, type AccountOverview, type AccountPhone, type AccountStorage } from "$lib/core";
import { adoptOverview, askSignOut, chordAccount, reset, UPDATE_URL } from "$lib/chordAccount.svelte";
import { resetStorage } from "$lib/accountStorage.svelte";
import { closeSettings, settings } from "$lib/settings.svelte";
import { reset as resetHook } from "$lib/hook.svelte";
import { reset as resetWorkspace, workspace } from "$lib/workspace.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));
vi.mock("$lib/persist", () => ({ persist: () => {} }));

const DAY = 86_400;
const nowSeconds = () => Math.floor(Date.now() / 1000);

/** The core stamps every overview it tells with a higher number. */
let seq = 0;
function told(overview: AccountOverview): AccountOverview {
  return { ...overview, seq: ++seq };
}

const fake = {
  calls: [] as unknown[][],
  machines: [] as AccountMachine[],
  removalSigned: true,
  storage: {
    usedBytes: 312 * 1024 * 1024,
    limitBytes: 1024 * 1024 * 1024,
    retentionDays: null as number | null,
    streams: [] as AccountStorage["streams"],
  } as AccountStorage,
  signOut: { outcome: "signedOut", removed: true, revoked: true } as unknown,
  phoneStartFails: false,
};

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
    hookStatus: async () => ({ installed: false, settings: "", events: "" }),
    hookStatusMany: async (projects: string[]) => projects.map(() => ({ installed: false, settings: "", events: "" })),
    accountSignIn: async () => {
      fake.calls.push(["signIn"]);
      return chordAccount.overview;
    },
    accountSignInCancel: async () => {
      fake.calls.push(["cancel"]);
    },
    accountSignOut: async () => {
      fake.calls.push(["signOut"]);
      return fake.signOut;
    },
    accountOverview: async () => told(SIGNED_OUT),
    accountMachines: async () => fake.machines,
    accountMachineRemove: async (id: string) => {
      fake.calls.push(["remove", id]);
      fake.machines = fake.machines.filter((machine) => machine.id !== id);
      return { machines: fake.machines, signed: fake.removalSigned };
    },
    hostingSet: async (open: boolean | null) => { fake.calls.push(["host", open]); },
    hostingState: async () => ({ open: false, answered: true, attached: [], keepAwake: false, heldAwake: false }),
    accountPhoneStart: async () => {
      fake.calls.push(["phoneStart"]);
      if (fake.phoneStartFails) throw new Error("too many codes were made in an hour; try again later");
      return signedIn({ phone: phone({ status: "open", code: "HX4F 9KQ2", qr: { size: 21, path: "M0 0h1v1h-1z" } }) });
    },
    accountPhoneCancel: async (pairing: string) => {
      fake.calls.push(["phoneCancel", pairing]);
      return signedIn({ phone: null });
    },
    accountPhoneAdd: async (pairing: string) => {
      fake.calls.push(["phoneAdd", pairing]);
      return signedIn({ phone: phone({ status: "adding" }) });
    },
    accountSwitch: async (part: "look" | "agentsAndPreferences" | "sessions", on: boolean) => {
      fake.calls.push(["switch", part, on]);
      return told({ ...chordAccount.overview, switches: { ...chordAccount.overview.switches, [part]: on } });
    },
    accountProjectSync: async (
      identity: { remote: string; subpath?: string | null },
      name: string,
      on: boolean,
    ) => {
      fake.calls.push(["projectSync", identity, name, on]);
      const sameId = (
        a: { remote: string; subpath?: string | null },
        b: { remote: string; subpath?: string | null },
      ) => a.remote === b.remote && (a.subpath ?? null) === (b.subpath ?? null);
      const display = identity.subpath ? `${identity.remote} · ${identity.subpath}` : identity.remote;
      const existing = chordAccount.overview.projects;
      const has = existing.some((project) => sameId(project.identity, identity));
      const next = has
        ? existing.map((project) => (sameId(project.identity, identity) ? { ...project, sync: on } : project))
        : on
          ? [...existing, { id: `proj-${identity.remote}-${identity.subpath ?? ""}`, identity, display, name, sync: true, never: [] }]
          : existing;
      return told({ ...chordAccount.overview, projects: next });
    },
    projectInfo: async (path: string) =>
      workspace.open.find((project) => project.path === path) ?? {
        path,
        name: path,
        repository: path,
        isGit: true,
        identity: null,
        identityWhy: "noRemote" as const,
      },
    openUrl: async (url: string) => {
      fake.calls.push(["openUrl", url]);
    },
    accountStorage: async () => fake.storage,
    accountStorageRetention: async (days: number | null) => {
      fake.calls.push(["storageRetention", days]);
      fake.storage = { ...fake.storage, retentionDays: days };
      return fake.storage;
    },
    accountStorageEvict: async (olderThan: number) => {
      fake.calls.push(["storageEvict", olderThan]);
      const nowSec = nowSeconds();
      let usedBytes = 0;
      const streams = fake.storage.streams.map((s) => {
        if (s.removedAt === null && s.lastUpload < olderThan) return { ...s, bytes: 0, removedAt: nowSec };
        if (s.removedAt === null) usedBytes += s.bytes;
        return s;
      });
      fake.storage = { ...fake.storage, usedBytes, streams };
      return fake.storage;
    },
  }),
}));

function signedIn(fields: Partial<AccountOverview> = {}): AccountOverview {
  return {
    ...SIGNED_OUT,
    seq: ++seq,
    signedIn: true,
    login: "maja-lind",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now() - 2 * 60_000,
    ...fields,
  };
}

function phone(fields: Partial<AccountPhone> = {}): AccountPhone {
  return {
    status: "request",
    pairing: "pair-1",
    code: null,
    qr: null,
    expires: nowSeconds() + 300,
    name: "Pixel 9",
    platform: "android",
    version: "1.0.0",
    digits: "482 913",
    asked: nowSeconds(),
    device: null,
    suggestNewKey: false,
    error: null,
    ...fields,
  };
}

const MACHINES: AccountMachine[] = [
  { id: "here", label: "Studio MacBook", platform: "macos", version: "1.0.0", registered: 0, lastSeen: nowSeconds(), current: true },
  { id: "mini", label: "Mac mini", platform: "macos", version: "1.0.0", registered: 0, lastSeen: nowSeconds() - 3 * DAY, current: false },
  { id: "air", label: null, platform: "linux", version: "0.9.4", registered: 0, lastSeen: nowSeconds() - 5 * DAY, current: false },
];

beforeEach(() => {
  reset();
  resetStorage();
  resetHook();
  resetWorkspace();
  closeSettings();
  settings.chordAccount = false;
  fake.calls = [];
  fake.phoneStartFails = false;
  fake.machines = MACHINES.map((machine) => ({ ...machine }));
  fake.removalSigned = true;
  fake.storage = {
    usedBytes: 312 * 1024 * 1024,
    limitBytes: 1024 * 1024 * 1024,
    retentionDays: null,
    streams: [],
  };
  fake.signOut = { outcome: "signedOut", removed: true, revoked: true };
});

describe("the Chord account tab in the settings", () => {
  it("stands at the sidebar's foot, after the list of tabs", () => {
    render(Settings);
    const list = screen.getByTestId("settings-tab-list");
    expect(within(list).queryByText("Chord account")).toBeNull();
    expect(within(list).getByText("Harness accounts")).toBeInTheDocument();
    const foot = screen.getByTestId("settings-foot");
    expect(within(foot).getByTestId("settings-tab-chordAccount")).toHaveTextContent("Chord account");
  });

  it("says Sign in signed out, and the login and the count signed in", async () => {
    adoptOverview(told(SIGNED_OUT));
    const view = render(Settings);
    expect(screen.getByTestId("settings-account-line")).toHaveTextContent("Sign in");
    expect(screen.getByTestId("settings-account-person")).toBeInTheDocument();
    view.unmount();
    const item = { kind: "agent", id: "a", name: "a", from: null, fromLabel: null, at: null, incoming: {}, here: {}, changed: [], digest: "x" };
    adoptOverview(signedIn({ waiting: [item] }));
    render(Settings);
    expect(screen.getByTestId("settings-account-line")).toHaveTextContent("maja-lind");
    expect(screen.getByTestId("settings-tab-count")).toHaveTextContent("1");
  });

  it("walks from the last tab of the list to the foot with the arrows", async () => {
    render(Settings);
    const last = screen.getByTestId("settings-tab-notifications");
    await fireEvent.click(last);
    await fireEvent.keyDown(last, { key: "ArrowDown" });
    expect(screen.getByTestId("settings-tab-chordAccount")).toHaveAttribute("aria-current", "page");
    expect(screen.getByTestId("settings-tab-chordAccount")).toHaveFocus();
  });

  it("is where the settings open from the mark's sign-out", async () => {
    adoptOverview(signedIn());
    askSignOut();
    render(Settings);
    expect(screen.getByTestId("settings-heading")).toHaveTextContent("Chord account");
    expect(screen.getByTestId("settings-tab-chordAccount")).toHaveAttribute("aria-current", "page");
    expect(screen.getByTestId("chord-account-sign-out-ask")).toHaveTextContent("Sign out on this machine?");
    expect(settings.chordAccount).toBe(false);
  });
});

describe("the account card", () => {
  it("signed out, is one card and one button", async () => {
    adoptOverview(told(SIGNED_OUT));
    render(ChordAccountTab);
    expect(screen.getByTestId("chord-account-name")).toHaveTextContent("Not signed in");
    expect(screen.queryByTestId("chord-account-syncs")).toBeNull();
    expect(screen.queryByTestId("chord-account-everywhere")).toBeNull();
    await fireEvent.click(screen.getByTestId("chord-account-sign-in"));
    expect(fake.calls).toEqual([["signIn"]]);
  });

  it("while signing in, offers to cancel", async () => {
    adoptOverview(told({ ...SIGNED_OUT, signingIn: true }));
    render(ChordAccountTab);
    expect(screen.getByTestId("chord-account-name")).toHaveTextContent("Signing in");
    await fireEvent.click(screen.getByTestId("chord-account-cancel"));
    expect(fake.calls).toEqual([["cancel"]]);
  });

  it("signed in, says who and where the sync stands", () => {
    adoptOverview(signedIn());
    render(ChordAccountTab);
    expect(screen.getByTestId("chord-account-name")).toHaveTextContent("maja-lind");
    expect(screen.getByTestId("chord-account-login")).toHaveTextContent("maja-lind on GitHub");
    expect(screen.getByTestId("chord-account-state")).toHaveTextContent("Up to date, synced 2 min ago");
    expect(screen.queryByTestId("chord-account-more")).toBeNull();
  });

  it("opens a sign-in that ran out under the card, with the way out", async () => {
    adoptOverview(signedIn({ signInRanOut: true }));
    render(ChordAccountTab);
    expect(screen.getByTestId("chord-account-state")).toHaveTextContent("Syncing is paused here");
    expect(screen.getByTestId("chord-account-state")).toHaveAttribute("data-tone", "warn");
    expect(screen.getByTestId("chord-account-more")).toHaveTextContent("Your sign-in on this machine has run out.");
    await fireEvent.click(screen.getByTestId("chord-account-sign-in-again"));
    expect(fake.calls).toEqual([["signIn"]]);
  });

  it("says a machine without the keys is not set up, and shows no switches", async () => {
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" } }));
    render(ChordAccountTab);
    expect(screen.getByTestId("chord-account-state")).toHaveTextContent("Not set up on this machine");
    expect(screen.getByTestId("chord-account-more")).toHaveTextContent("not set up on this one yet");
    expect(screen.getByTestId("chord-account-more-sign-out")).toBeInTheDocument();
    expect(screen.queryByTestId("account-key")).toBeNull();
    await fireEvent.click(screen.getByTestId("chord-account-set-up"));
    expect(chordAccount.setUp).toBe(true);
    expect(screen.queryByTestId("chord-account-syncs")).toBeNull();
    expect(screen.getByTestId("chord-account-everywhere")).toBeInTheDocument();
  });

  it("says a machine with no keychain cannot hold the account", () => {
    adoptOverview(told({ ...SIGNED_OUT, noKeychain: true }));
    render(ChordAccountTab);
    expect(screen.getByTestId("chord-account-line")).toHaveTextContent("This machine has no keychain Chord can use");
    expect(screen.queryByTestId("chord-account-sign-in")).toBeNull();
  });

  it("asks before signing out, and signs out on yes", async () => {
    adoptOverview(signedIn());
    render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("chord-account-sign-out"));
    expect(screen.getByTestId("chord-account-sign-out")).toBeDisabled();
    await fireEvent.click(screen.getByTestId("chord-account-sign-out-cancel"));
    expect(screen.queryByTestId("chord-account-sign-out-ask")).toBeNull();
    await fireEvent.click(screen.getByTestId("chord-account-sign-out"));
    await fireEvent.click(screen.getByTestId("chord-account-sign-out-confirm"));
    await waitFor(() => expect(screen.getByTestId("chord-account-name")).toHaveTextContent("Not signed in"));
    expect(fake.calls).toEqual([["signOut"]]);
  });

  it("says why a sign-out was refused", async () => {
    fake.signOut = { outcome: "keyNotKept" };
    adoptOverview(signedIn());
    render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("chord-account-sign-out"));
    await fireEvent.click(screen.getByTestId("chord-account-sign-out-confirm"));
    await waitFor(() =>
      expect(screen.getByTestId("chord-account-key-not-kept")).toHaveTextContent(
        "Your account key exists only on this machine",
      ),
    );
    expect(screen.getByTestId("chord-account-name")).toHaveTextContent("maja-lind");
    await fireEvent.click(screen.getByTestId("chord-account-key-ok"));
    expect(screen.queryByTestId("chord-account-key-not-kept")).toBeNull();
  });
});

describe("what syncs", () => {
  const part = (name: string) => screen.getByTestId("chord-account-syncs").querySelector(`[data-part="${name}"]`)!;

  it("has switches for look, agents and preferences, and sessions, with info tips", async () => {
    adoptOverview(signedIn());
    render(ChordAccountTab);
    expect(screen.getAllByTestId("sync-part").map((row) => row.getAttribute("data-part"))).toEqual([
      "look",
      "agentsAndPreferences",
      "sessions",
    ]);
    await fireEvent.focus(screen.getByTestId("chord-account-locked-info"));
    expect(screen.getByRole("tooltip")).toHaveTextContent("Chord's server cannot read it.");
    await fireEvent.blur(screen.getByTestId("chord-account-locked-info"));

    await fireEvent.focus(screen.getByTestId("sync-part-info-look"));
    expect(screen.getByRole("tooltip")).toHaveTextContent("Theme, palette, fonts and background");
    await fireEvent.blur(screen.getByTestId("sync-part-info-look"));

    await fireEvent.click(within(part("look") as HTMLElement).getByTestId("sync-part-switch"));
    expect(fake.calls).toEqual([["switch", "look", false]]);
    await waitFor(() =>
      expect(within(part("look") as HTMLElement).getByTestId("sync-part-switch")).toHaveAttribute(
        "aria-checked",
        "false",
      ),
    );
  });

  it("folds Projects that sync, toggles a project switch, and disables projects with no remote", async () => {
    const chordId = { remote: "github.com/elva-labs/chord" };
    const taxId = { remote: "github.com/acme/tax-returns" };
    const portalId = { remote: "github.com/acme/client-portal", subpath: "apps/web" };
    workspace.open = [
      {
        path: "/code/chord",
        name: "chord",
        repository: "/code/chord",
        isGit: true,
        identity: chordId,
        identityWhy: null,
      },
      {
        path: "/code/tax-returns",
        name: "tax-returns",
        repository: "/code/tax-returns",
        isGit: true,
        identity: taxId,
        identityWhy: null,
      },
      {
        path: "/code/scratch",
        name: "scratch",
        repository: null,
        isGit: false,
        identity: null,
        identityWhy: "noRemote",
      },
    ];
    adoptOverview(
      signedIn({
        projects: [
          { id: "id-chord", identity: chordId, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] },
          { id: "id-portal", identity: portalId, display: "github.com/acme/client-portal · apps/web", name: "client-portal", sync: true, never: [] },
        ],
      }),
    );
    render(ChordAccountTab);
    expect(screen.getByTestId("sync-projects-count")).toHaveTextContent("2 of 4");
    expect(screen.queryByTestId("sync-projects-list")).toBeNull();

    await fireEvent.click(screen.getByTestId("sync-projects-fold"));
    expect(screen.queryByTestId("sync-projects-disabled-reason")).toBeNull();
    const rows = screen.getAllByTestId("sync-project-row");
    expect(rows).toHaveLength(4);
    expect(rows[0]).toHaveTextContent("chord");
    expect(rows[0]).toHaveTextContent("github.com/elva-labs/chord");
    expect(within(rows[0]).getByTestId("sync-project-switch")).toHaveAttribute("aria-checked", "true");

    expect(rows[1]).toHaveTextContent("tax-returns");
    expect(rows[1]).toHaveTextContent("Off");
    expect(within(rows[1]).getByTestId("sync-project-switch")).toHaveAttribute("aria-checked", "false");

    expect(rows[2]).toHaveTextContent("scratch");
    expect(rows[2]).toHaveTextContent("Add a git remote to sync");
    const scratchSwitch = within(rows[2]).getByTestId("sync-project-switch");
    expect(scratchSwitch).toBeDisabled();
    const scratchDescribedBy = scratchSwitch.getAttribute("aria-describedby");
    expect(scratchDescribedBy).toBeTruthy();
    expect(document.getElementById(scratchDescribedBy!)).toHaveTextContent("Add a git remote to sync");
    const whyInfo = within(rows[2]).getByTestId("sync-project-why-info");
    await fireEvent.focus(whyInfo);
    expect(screen.getByRole("tooltip")).toHaveTextContent("A remote lets your machines match this project.");
    await fireEvent.blur(whyInfo);

    // Account-only subfolder project from another machine shows its display form.
    expect(rows[3]).toHaveTextContent("client-portal");
    expect(rows[3]).toHaveTextContent("github.com/acme/client-portal · apps/web");

    // Switching tax-returns on calls accountProjectSync and updates the count.
    await fireEvent.click(within(rows[1]).getByTestId("sync-project-switch"));
    expect(fake.calls).toEqual([["projectSync", taxId, "tax-returns", true]]);
    await waitFor(() => expect(screen.getByTestId("sync-projects-count")).toHaveTextContent("3 of 4"));
  });

  it("explains why project switches are disabled when Sessions is off or read-only, linked by aria-describedby", async () => {
    const chordId = { remote: "github.com/elva-labs/chord" };
    workspace.open = [
      {
        path: "/code/chord",
        name: "chord",
        repository: "/code/chord",
        isGit: true,
        identity: chordId,
        identityWhy: null,
      },
      {
        path: "/code/scratch",
        name: "scratch",
        repository: null,
        isGit: false,
        identity: null,
        identityWhy: "noRemote",
      },
    ];
    adoptOverview(
      signedIn({
        switches: { look: true, agentsAndPreferences: true, sessions: false },
        projects: [{ id: "id-chord", identity: chordId, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] }],
      }),
    );
    const view = render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("sync-projects-fold"));
    const offReason = screen.getByTestId("sync-projects-disabled-reason");
    expect(offReason).toHaveTextContent("Turn Sessions on above to change which projects sync.");
    const rows = screen.getAllByTestId("sync-project-row");
    const chordSwitch = within(rows[0]).getByTestId("sync-project-switch");
    expect(chordSwitch).toBeDisabled();
    expect(chordSwitch).toHaveAttribute("aria-describedby", "sync-projects-disabled-reason");
    expect(document.getElementById("sync-projects-disabled-reason")).toHaveTextContent(
      "Turn Sessions on above to change which projects sync.",
    );
    // The no-remote row still points at its own no-remote explanation.
    const scratchSwitch = within(rows[1]).getByTestId("sync-project-switch");
    expect(scratchSwitch).toBeDisabled();
    expect(scratchSwitch.getAttribute("aria-describedby")).not.toBe("sync-projects-disabled-reason");

    // Newer Sessions schema: shows the update explanation and associates it.
    view.unmount();
    adoptOverview(
      signedIn({
        newerKinds: ["project"],
        projects: [{ id: "id-chord", identity: chordId, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] }],
      }),
    );
    render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("sync-projects-fold"));
    const updateReason = screen.getByTestId("sync-projects-disabled-reason");
    expect(updateReason).toHaveTextContent("Update Chord to change which projects sync.");
    const updatedSwitch = within(screen.getAllByTestId("sync-project-row")[0]).getByTestId("sync-project-switch");
    expect(updatedSwitch).toBeDisabled();
    expect(updatedSwitch).toHaveAttribute("aria-describedby", "sync-projects-disabled-reason");
  });

  it("reads a part a newer Chord saved only, and offers the update", async () => {
    adoptOverview(signedIn({ newerKinds: ["agent"] }));
    render(ChordAccountTab);
    const row = part("agentsAndPreferences") as HTMLElement;
    expect(within(row).getByTestId("sync-part-read-only")).toHaveTextContent("Read only");
    expect(within(row).getByTestId("sync-part-switch")).toBeDisabled();
    expect(part("look").getAttribute("data-read-only")).toBeNull();
    await fireEvent.click(within(row).getByTestId("sync-part-update"));
    expect(fake.calls).toEqual([["openUrl", UPDATE_URL]]);
  });

  it("says a style sheet too large stays on this machine", () => {
    adoptOverview(signedIn({ styleTooLarge: true }));
    render(ChordAccountTab);
    expect(within(part("look") as HTMLElement).getByTestId("sync-style-too-large")).toHaveTextContent(
      "over 96 KiB, so it stays on this machine",
    );
  });
});

describe("the machines", () => {
  it("lists this machine first, with each one's platform, version and when it was last seen", async () => {
    adoptOverview(signedIn({ machineName: "Studio MacBook" }));
    render(RemoteMachinesTab);
    await waitFor(() => expect(screen.getAllByTestId("machine-row")).toHaveLength(2));
    expect(screen.getByTestId("machines-count")).toHaveTextContent("3 machines");
    const here = screen.getByTestId("this-machine-row");
    const [mini, air] = screen.getAllByTestId("machine-row");
    expect(here).toHaveTextContent("Studio MacBook");
    expect(here).toHaveTextContent("macOS · Chord 1.0.0 · Active now");
    expect(within(here).queryByTestId("machine-remove")).toBeNull();
    expect(mini).toHaveTextContent("last seen 3 days ago");
    expect(air).toHaveTextContent("Unnamed machine");
    expect(air.querySelector("small")?.textContent).toContain("Chord 0.9.4");
  });

  it("asks in the row before removing one, and removes it on yes", async () => {
    adoptOverview(signedIn());
    render(RemoteMachinesTab);
    await waitFor(() => expect(screen.getAllByTestId("machine-row")).toHaveLength(2));
    const mini = screen.getAllByTestId("machine-row")[0];
    await fireEvent.click(within(mini).getByTestId("machine-remove"));
    expect(screen.getByTestId("machine-remove-ask")).toHaveTextContent(
      "Remove Mac mini? It is signed out and gets nothing more from your account, and its connections to your other machines through Chord's relay close at once.",
    );
    expect(mini.lastElementChild).toBe(screen.getByTestId("machine-remove-ask"));
    await fireEvent.click(screen.getByTestId("machine-remove-cancel"));
    expect(screen.queryByTestId("machine-remove-ask")).toBeNull();
    expect(fake.calls).toEqual([]);

    await fireEvent.click(within(mini).getByTestId("machine-remove"));
    await fireEvent.click(screen.getByTestId("machine-remove-confirm"));
    await waitFor(() => expect(screen.getAllByTestId("machine-row")).toHaveLength(1));
    expect(fake.calls).toEqual([["remove", "mini"]]);
  });
});

describe("phones", () => {
  const PIXEL: AccountMachine = {
    id: "pixel",
    label: "Pixel 9",
    platform: "android",
    version: "1.0.0",
    registered: 0,
    lastSeen: nowSeconds(),
    current: false,
    addedBy: "mini",
  };

  it("are listed after the machines and counted apart", async () => {
    fake.machines = [PIXEL, ...fake.machines];
    adoptOverview(signedIn());
    render(RemoteMachinesTab);
    await waitFor(() => expect(screen.getAllByTestId("machine-row")).toHaveLength(3));
    expect(screen.getByTestId("machines-count")).toHaveTextContent("3 machines, 1 phone");
    const last = screen.getAllByTestId("machine-row")[2];
    expect(last).toHaveAttribute("data-phone", "true");
    expect(last).toHaveTextContent("Android · last seen just now");
    expect(within(last).getByTestId("machine-remove")).toBeEnabled();
  });

  it("go with the machine that added them only when ticked", async () => {
    fake.machines = [...fake.machines, PIXEL];
    adoptOverview(signedIn());
    render(RemoteMachinesTab);
    await waitFor(() => expect(screen.getAllByTestId("machine-row")).toHaveLength(3));
    await fireEvent.click(within(screen.getAllByTestId("machine-row")[0]).getByTestId("machine-remove"));
    const offer = screen.getByTestId("machine-remove-phones");
    expect(offer).toHaveTextContent("Pixel 9Added by Mac mini");
    const box = within(offer).getByRole("checkbox");
    expect(box).not.toBeChecked();
    await fireEvent.click(box);
    await fireEvent.click(screen.getByTestId("machine-remove-confirm"));
    await waitFor(() => expect(screen.getAllByTestId("machine-row")).toHaveLength(1));
    expect(fake.calls).toEqual([
      ["remove", "mini"],
      ["remove", "pixel"],
    ]);
    expect(screen.queryByTestId("machine-removed-unsigned")).toBeNull();
  });

  it("are named with their machine when neither removal was signed", async () => {
    fake.machines = [...fake.machines, PIXEL];
    fake.removalSigned = false;
    adoptOverview(signedIn());
    render(RemoteMachinesTab);
    await waitFor(() => expect(screen.getAllByTestId("machine-row")).toHaveLength(3));
    await fireEvent.click(within(screen.getAllByTestId("machine-row")[0]).getByTestId("machine-remove"));
    await fireEvent.click(within(screen.getByTestId("machine-remove-phones")).getByRole("checkbox"));
    await fireEvent.click(screen.getByTestId("machine-remove-confirm"));
    const line = await screen.findByTestId("machine-removed-unsigned");
    await waitFor(() => expect(line).toHaveTextContent("Mac mini and Pixel 9 were removed without a signed statement"));
    expect(line).toHaveTextContent("learn of them from the account only. Make a new account key to keep them out.");
  });

  it("are added with a code shown here, then Add beside the digits", async () => {
    adoptOverview(signedIn());
    render(RemoteMachinesTab);
    await fireEvent.click(screen.getByTestId("add-device"));
    await fireEvent.click(screen.getByTestId("phone-start"));
    await waitFor(() => expect(screen.getByTestId("phone-short")).toHaveTextContent("HX4F 9KQ2"));
    expect(screen.getByTestId("phone-code")).toHaveTextContent("Install Chord for Android: github.com/elva-labs/chord/releases.");
    const download = screen.getByTestId("phone-download");
    expect(download).toHaveAttribute("href", "https://github.com/elva-labs/chord/releases");
    await fireEvent.click(download);
    expect(fake.calls.pop()).toEqual(["openUrl", "https://github.com/elva-labs/chord/releases"]);
    expect(screen.getByTestId("phone-qr")).toBeInTheDocument();
    expect(screen.getByTestId("phone-after")).toBeInTheDocument();

    render(ChordAccountTab);
    adoptOverview(signedIn({ phone: phone() }));
    await waitFor(() => expect(screen.getByTestId("phone-digits")).toHaveTextContent("482 913"));
    expect(screen.queryByTestId("phone-row")).toBeNull();
    await fireEvent.click(screen.getByTestId("phone-add"));
    await waitFor(() => expect(screen.getByTestId("phone-said")).toHaveAttribute("data-status", "adding"));
    expect(fake.calls).toEqual([["phoneStart"], ["phoneAdd", "pair-1"]]);
  });

  it("say by the button why no code was made, also under how the last one ended", async () => {
    adoptOverview(signedIn({ phone: phone({ status: "notMe" }) }));
    render(RemoteMachinesTab);
    fake.phoneStartFails = true;
    await fireEvent.click(screen.getByTestId("add-device"));
    await fireEvent.click(screen.getByTestId("phone-start"));
    const error = await screen.findByTestId("phone-error");
    expect(error).toHaveTextContent("No code was made.");
    expect(screen.getByTestId("phone-row").nextElementSibling).toBe(error);
  });

  it("ask whether to open this machine once added, while it is closed", async () => {
    adoptOverview(signedIn({ phone: phone({ status: "added" }) }));
    render(ChordAccountTab);
    expect(screen.getByTestId("host-open-ask")).toHaveTextContent("The phone can open this machine once you let it.");
    await fireEvent.click(screen.getByTestId("host-open-cancel"));
    await waitFor(() => expect(screen.queryByTestId("phone-said")).toBeNull());
    expect(fake.calls).toEqual([["host", null], ["phoneCancel", "pair-1"]]);
  });

  it("cannot be added without the account key here", async () => {
    adoptOverview(signedIn({ keys: "notHere" }));
    render(RemoteMachinesTab);
    await fireEvent.click(screen.getByTestId("add-device"));
    expect(screen.queryByTestId("phone-row")).toBeNull();
  });
});

describe("storage", () => {
  const MB = 1024 * 1024;
  const GB = 1024 * MB;

  it("shows Sessions usage, changes retention, and frees older cloud copies", async () => {
    const nowSec = nowSeconds();
    fake.storage = {
      usedBytes: 312 * MB,
      limitBytes: GB,
      retentionDays: null,
      streams: [
        { id: "old-1", bytes: 140 * MB, lastUpload: nowSec - 45 * DAY, removedAt: null },
        { id: "old-2", bytes: 40 * MB, lastUpload: nowSec - 120 * DAY, removedAt: null },
        { id: "fresh", bytes: 132 * MB, lastUpload: nowSec - 2 * DAY, removedAt: null },
      ],
    };
    adoptOverview(signedIn({ storage: fake.storage }));
    render(ChordAccountTab);

    expect(screen.getByTestId("chord-account-storage")).toBeInTheDocument();
    expect(screen.getByTestId("storage-usage")).toHaveTextContent("312 MB of 1 GB");
    expect(screen.getByTestId("storage-retention-summary")).toHaveTextContent("Oldest leave first");

    await fireEvent.click(screen.getByTestId("storage-fold"));
    expect(screen.getByTestId("storage-say")).toHaveTextContent("Oldest cloud copies leave first.");

    const select = screen.getByTestId("storage-retention-select") as HTMLSelectElement;
    await fireEvent.change(select, { target: { value: "90" } });
    expect(fake.calls).toEqual([["storageRetention", 90]]);

    await fireEvent.click(screen.getByTestId("storage-free-open"));
    expect(screen.getByTestId("storage-bar-leaving")).toHaveAttribute("aria-label", "Would leave: 180 MB");
    expect(screen.getByTestId("storage-leaving-legend")).toHaveTextContent("Would leave: 180 MB");
    expect(screen.getByTestId("storage-free-summary")).toHaveTextContent("Remove 2 cloud copies.");
    expect(screen.getByTestId("storage-free-confirm")).toHaveTextContent("Take out 180 MB");

    await fireEvent.click(screen.getByTestId("storage-age-90"));
    expect(screen.getByTestId("storage-free-summary")).toHaveTextContent("Remove 1 cloud copy.");
    expect(screen.getByTestId("storage-free-confirm")).toHaveTextContent("Take out 40 MB");

    await fireEvent.click(screen.getByTestId("storage-free-confirm"));
    await waitFor(() => expect(screen.getByTestId("storage-usage")).toHaveTextContent("272 MB of 1 GB"));
    expect(screen.queryByTestId("storage-free-inset")).toBeNull();
  });

  it("shows the calm warning strip when storage is full", () => {
    const nowSec = nowSeconds();
    fake.storage = {
      usedBytes: GB,
      limitBytes: GB,
      retentionDays: null,
      streams: [
        { id: "gone", bytes: 0, lastUpload: nowSec - 80 * DAY, removedAt: nowSec - 2 * DAY },
      ],
    };
    adoptOverview(signedIn({ storage: fake.storage }));
    render(ChordAccountTab);

    expect(screen.getByTestId("storage-meter")).toHaveAttribute("data-full", "true");
    expect(screen.getByTestId("storage-full-strip")).toHaveTextContent("Full.");
    expect(screen.getByTestId("storage-full-strip")).toHaveTextContent("1 old cloud copy left this week.");
  });
});
