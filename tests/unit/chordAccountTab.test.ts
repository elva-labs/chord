import { withLoginCore } from "../fakeLogins";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import RemoteMachinesTab from "$lib/components/RemoteMachinesTab.svelte";
import ChordAccountTab from "$lib/components/ChordAccountTab.svelte";
import Settings from "$lib/components/Settings.svelte";
import { SIGNED_OUT, type AccountMachine, type AccountOverview, type AccountPhone } from "$lib/core";
import { adoptOverview, askSignOut, chordAccount, reset, UPDATE_URL } from "$lib/chordAccount.svelte";
import { androidAddress, RELEASES } from "$lib/androidFile";
import { machines } from "$lib/machines.svelte";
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
  signOut: { outcome: "signedOut", removed: true, revoked: true } as unknown,
  phoneStartFails: false,
  /** The addresses drawn as QR codes, and whether any is. */
  drawn: [] as string[],
  draws: true,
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
    qrCode: async (text: string) => {
      fake.drawn.push(text);
      return fake.draws ? { size: 21, path: "M0 0h1v1h-1z" } : null;
    },
    accountPhoneStart: async () => {
      fake.calls.push(["phoneStart"]);
      if (fake.phoneStartFails) throw new Error("too many codes were made in an hour; try again later");
      return signedIn({ phone: phone({ status: "open", code: "HX4F 9KQ2", qr: { size: 21, path: "M0 0h1v1h-1z" } }) });
    },
    accountPhoneCancel: async (pairing: string) => {
      fake.calls.push(["phoneCancel", pairing]);
      return signedIn({ phone: null });
    },
    accountPhoneAdd: async (pairing: string, digits: string) => {
      fake.calls.push(["phoneAdd", pairing, digits]);
      return signedIn({ phone: phone({ status: "adding" }) });
    },
    accountSwitch: async (part: "look" | "agentsAndPreferences", on: boolean) => {
      fake.calls.push(["switch", part, on]);
      return told({ ...chordAccount.overview, switches: { ...chordAccount.overview.switches, [part]: on } });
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
  resetHook();
  resetWorkspace();
  closeSettings();
  settings.chordAccount = false;
  fake.calls = [];
  fake.phoneStartFails = false;
  fake.drawn = [];
  fake.draws = true;
  fake.machines = MACHINES.map((machine) => ({ ...machine }));
  fake.removalSigned = true;
  fake.signOut = { outcome: "signedOut", removed: true, revoked: true };
});

describe("the Chord account tab in the settings", () => {
  it("stands at the sidebar's foot, after the list of tabs", () => {
    render(Settings);
    const list = screen.getByTestId("settings-tab-list");
    expect(within(list).queryByText("Chord account")).toBeNull();
    expect(within(list).getByText("Harnesses")).toBeInTheDocument();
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

  it("has switches for look, agents and preferences, with info tips", async () => {
    adoptOverview(signedIn());
    render(ChordAccountTab);
    expect(screen.getAllByTestId("sync-part").map((row) => row.getAttribute("data-part"))).toEqual([
      "look",
      "agentsAndPreferences",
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
    await fireEvent.click(await screen.findByTestId("add-device"));
    await fireEvent.click(screen.getByTestId("add-phone"));
    await fireEvent.click(screen.getByTestId("phone-start"));
    await waitFor(() => expect(screen.getByTestId("phone-short")).toHaveTextContent("HX4F 9KQ2"));
    expect(screen.getByTestId("phone-qr")).toBeInTheDocument();
    expect(screen.queryByTestId("phone-app")).toBeNull();

    adoptOverview(signedIn({ phone: phone() }));
    await waitFor(() => expect(screen.getByTestId("phone-digits")).toHaveValue(""));
    expect(screen.queryByTestId("add-phone-steps")).toBeNull();
    // Add waits a moment on a phone that asks where something else stood.
    expect(screen.getByTestId("phone-add")).toBeDisabled();
    await fireEvent.input(screen.getByTestId("phone-digits"), { target: { value: "482913" } });
    await waitFor(() => expect(screen.getByTestId("phone-add")).toBeEnabled());
    await fireEvent.click(screen.getByTestId("phone-add"));
    await waitFor(() => expect(screen.getByTestId("phone-said")).toHaveAttribute("data-status", "adding"));
    expect(fake.calls).toEqual([["phoneStart"], ["phoneAdd", "pair-1", "482913"]]);
  });

  it("say by the button why no code was made, also under how the last one ended", async () => {
    adoptOverview(signedIn({ phone: phone({ status: "notMe" }) }));
    render(RemoteMachinesTab);
    fake.phoneStartFails = true;
    await fireEvent.click(await screen.findByTestId("add-device"));
    await fireEvent.click(screen.getByTestId("add-phone"));
    await fireEvent.click(screen.getByTestId("phone-start"));
    const error = await screen.findByTestId("phone-error");
    expect(error).toHaveTextContent("No code was made.");
    expect(screen.getByTestId("add-phone-steps")).toContainElement(error);
    expect(screen.getAllByTestId("phone-error")).toHaveLength(1);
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
    expect(screen.queryByTestId("add-device")).toBeNull();
    expect(screen.queryByTestId("add-phone")).toBeNull();
    expect(screen.getByTestId("add-first-row")).toHaveTextContent("Set up this machine first");
  });

  describe("the picture that fetches the app", () => {
    async function steps() {
      adoptOverview(signedIn());
      render(RemoteMachinesTab);
      await fireEvent.click(await screen.findByTestId("add-device"));
      await fireEvent.click(screen.getByTestId("add-phone"));
    }
    afterEach(() => {
      vi.unstubAllEnvs();
      machines.app = null;
    });

    it("opens this version's file from a beta", async () => {
      vi.stubEnv("DEV", false);
      machines.app = "1.0.0-beta.48";
      await steps();
      await screen.findByTestId("phone-app-qr");
      expect(fake.drawn.at(-1)).toBe(androidAddress("1.0.0-beta.48", false));
      expect(screen.getByTestId("phone-app-caption")).toHaveTextContent("Downloads the app");
      expect(screen.getByTestId("phone-step-install")).toHaveTextContent("and open the file.");
    });

    it.each([["a development build", true, "1.0.0-beta.48"], ["a version whose release has no file", false, "1.0.0-rc.1"]])(
      "opens the releases from %s",
      async (_what, development, version) => {
        vi.stubEnv("DEV", development);
        machines.app = version;
        await steps();
        await screen.findByTestId("phone-app-qr");
        expect(fake.drawn.at(-1)).toBe(RELEASES);
        expect(screen.getByTestId("phone-app-caption")).toHaveTextContent("Opens the releases");
        expect(screen.getByTestId("phone-step-install")).toHaveTextContent("the newest file that ends in arm64.apk");
      },
    );

    it("is a link where it cannot be drawn", async () => {
      fake.draws = false;
      await steps();
      const link = await screen.findByTestId("phone-download");
      expect(link).toHaveAttribute("href", RELEASES);
      await fireEvent.click(link);
      expect(fake.calls).toEqual([["openUrl", RELEASES]]);
    });
  });
});
