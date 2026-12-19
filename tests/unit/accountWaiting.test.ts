import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import ChordAccountTab from "$lib/components/ChordAccountTab.svelte";
import AccountOffer from "$lib/components/AccountOffer.svelte";
import Settings from "$lib/components/Settings.svelte";
import { SIGNED_OUT, type AccountKeptCopy, type AccountOverview, type AccountWaiting } from "$lib/core";
import { adoptOverview, chordAccount, reset } from "$lib/chordAccount.svelte";
import { closeSettings, settings } from "$lib/settings.svelte";
import { reset as resetHook, hook } from "$lib/hook.svelte";
import { reset as resetWorkspace } from "$lib/workspace.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));
vi.mock("$lib/persist", () => ({ persist: () => {} }));

const calls: unknown[][] = [];

/** The core stamps every overview it tells with a higher number. */
let seq = 0;
function told(overview: AccountOverview): AccountOverview {
  return { ...overview, seq: ++seq };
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
    hookStatus: async () => ({ installed: false, settings: "", events: "" }),
    hookStatusMany: async (projects: string[]) => projects.map(() => ({ installed: false, settings: "", events: "" })),
    accountOverview: async () => told(SIGNED_OUT),
    accountMachines: async () => [],
    accountApprove: async (kind: string, id: string) => {
      calls.push(["approve", kind, id]);
      return { applied: true, overview: without(kind, id) };
    },
    accountDecline: async (kind: string, id: string) => {
      calls.push(["decline", kind, id]);
      return without(kind, id);
    },
    accountReopen: async (kind: string, id: string) => {
      calls.push(["reopen", kind, id]);
      const item = WAITING.find((change) => change.kind === kind && change.id === id)!;
      return told({ ...chordAccount.overview, waiting: [...chordAccount.overview.waiting, item] });
    },
    accountKeptRemove: async (kind: string, id: string) => {
      calls.push(["keptRemove", kind, id]);
      if (id === "fails") throw new Error("the settings file cannot be written");
      return withoutKept(kind, id);
    },
    accountKeptWriteBack: async (kind: string, id: string) => {
      calls.push(["keptWriteBack", kind, id]);
      return withoutKept(kind, id);
    },
    accountMetDismiss: async (kind: string, id: string) => {
      calls.push(["metDismiss", kind, id]);
      return told({ ...chordAccount.overview, met: chordAccount.overview.met.filter((met) => met.id !== id) });
    },
    pluginAdd: async (location: string, reference: string | null) => {
      calls.push(["pluginAdd", location, reference]);
      if (!location.includes("good")) throw new Error("repository not found");
      return { id: "s", kind: "git", location, reference, commit: "c", newer: null, error: null, known: false, plugins: [] };
    },
  }),
}));

function without(kind: string, id: string): AccountOverview {
  const overview = chordAccount.overview;
  return told({ ...overview, waiting: overview.waiting.filter((item) => item.kind !== kind || item.id !== id) });
}

function withoutKept(kind: string, id: string): AccountOverview {
  const overview = chordAccount.overview;
  return told({ ...overview, kept: overview.kept.filter((item) => item.kind !== kind || item.id !== id) });
}

const KEPT: AccountKeptCopy[] = [
  { kind: "theme", id: "t", name: "Dusk", at: Date.now() - 3 * 3_600_000 },
  { kind: "agent", id: "a", name: "Scout", at: Date.now() - 30_000 },
];

const AGENT = { title: "Reviewer", model: null, effort: null, readsOnly: true };

const WAITING: AccountWaiting[] = [
  {
    kind: "agent",
    id: "r",
    name: "Reviewer",
    from: "m",
    fromLabel: "Mac mini",
    at: Date.now() - 20 * 60_000,
    here: { ...AGENT, description: "You review a change.\nPoint out style problems as well as bugs.\nEnd with one line." },
    incoming: { ...AGENT, description: "You review a change.\nLeave style to the formatter.\nEnd with one line." },
    changed: ["description"],
    digest: "d-r",
  },
  {
    kind: "hooks",
    id: "main",
    name: null,
    from: "m",
    fromLabel: "Mac mini",
    at: Date.now() - 26 * 3_600_000,
    here: { everywhere: false },
    incoming: { everywhere: true },
    changed: ["everywhere"],
    digest: "d-h",
  },
];

function signedIn(fields: Partial<AccountOverview> = {}): AccountOverview {
  return { ...SIGNED_OUT, seq: ++seq, signedIn: true, login: "maja-lind", keys: "held", sync: { state: "running" }, lastSynced: Date.now(), ...fields };
}

beforeEach(() => {
  reset();
  resetHook();
  resetWorkspace();
  closeSettings();
  settings.chordAccount = false;
  localStorage.clear();
  calls.length = 0;
});

describe("waiting for your yes", () => {
  it("lists each change with its kind and what happened where and when", () => {
    adoptOverview(signedIn({ waiting: WAITING }));
    render(ChordAccountTab);
    const rows = screen.getAllByTestId("waiting-row");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("Reviewer");
    expect(rows[0]).toHaveTextContent("agent");
    expect(within(rows[0]).getByTestId("waiting-line")).toHaveTextContent("Its description changed on Mac mini, 20 minutes ago");
    expect(within(rows[1]).getByTestId("waiting-line")).toHaveTextContent("Turned on from Mac mini, yesterday");
    expect(screen.queryByTestId("waiting-change")).toBeNull();
    expect(screen.getByTestId("waiting-after")).toHaveTextContent("Until you say yes, this machine keeps what it had.");
  });

  it("opens a row in place to the change, and answers it", async () => {
    adoptOverview(signedIn({ waiting: WAITING }));
    render(ChordAccountTab);
    await fireEvent.click(within(screen.getAllByTestId("waiting-row")[0]).getByTestId("waiting-look"));
    const change = screen.getByTestId("waiting-change");
    expect(within(change).getByTestId("waiting-line-del")).toHaveTextContent("Point out style problems as well as bugs.");
    expect(within(change).getByTestId("waiting-line-add")).toHaveTextContent("Leave style to the formatter.");
    expect(within(change).getByTestId("waiting-note")).toHaveTextContent("Model, effort and files did not change");
    expect(within(change).getByTestId("waiting-use")).toHaveTextContent("Use it here");
    await fireEvent.click(within(change).getByTestId("waiting-use"));
    expect(calls).toEqual([["approve", "agent", "r"]]);
    const done = await screen.findByTestId("waiting-answered");
    expect(done).toHaveTextContent("Reviewer uses Mac mini's description");
    expect(screen.getAllByTestId("waiting-row")).toHaveLength(1);
  });

  it("says hooks' answers in their own words, and says when all are answered", async () => {
    adoptOverview(signedIn({ waiting: [WAITING[1]] }));
    render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("waiting-look"));
    expect(screen.getByTestId("waiting-facts")).toHaveTextContent("On in every project");
    expect(screen.getByTestId("waiting-use")).toHaveTextContent("Turn them on here");
    await fireEvent.click(screen.getByTestId("waiting-keep"));
    expect(calls).toEqual([["decline", "hooks", "main"]]);
    expect(await screen.findByTestId("waiting-answered")).toHaveTextContent("Hooks stay off here");
    expect(screen.getByTestId("waiting-after")).toHaveTextContent("All answered. This list goes away when you close Settings.");
  });

  it("takes an answer back with Undo, and the change waits again", async () => {
    adoptOverview(signedIn({ waiting: [WAITING[1]] }));
    render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("waiting-look"));
    await fireEvent.click(screen.getByTestId("waiting-keep"));
    await fireEvent.click(await screen.findByTestId("waiting-undo"));
    expect(calls).toEqual([
      ["decline", "hooks", "main"],
      ["reopen", "hooks", "main"],
    ]);
    expect(await screen.findByTestId("waiting-row")).toBeInTheDocument();
    expect(screen.queryByTestId("waiting-answered")).toBeNull();
  });

  it("has no list when nothing waits", () => {
    adoptOverview(signedIn());
    render(ChordAccountTab);
    expect(screen.queryByTestId("account-waiting")).toBeNull();
  });

  it("carries the count on the Chord account tab, and forgets the answered as the settings close", async () => {
    adoptOverview(signedIn({ waiting: WAITING }));
    settings.chordAccount = true;
    const view = render(Settings);
    expect(screen.getByTestId("settings-tab-count")).toHaveTextContent("2");
    await fireEvent.click(within(screen.getAllByTestId("waiting-row")[1]).getByTestId("waiting-look"));
    await fireEvent.click(screen.getByTestId("waiting-use"));
    await screen.findByTestId("waiting-answered");
    expect(screen.getByTestId("settings-tab-count")).toHaveTextContent("1");
    view.unmount();
    expect(chordAccount.answered).toEqual([]);
  });
});

describe("kept here, gone from the account", () => {
  it("lists each in the same list, with its kind, when, and the two answers", () => {
    adoptOverview(signedIn({ kept: KEPT }));
    render(ChordAccountTab);
    const rows = screen.getAllByTestId("kept-row");
    expect(rows).toHaveLength(2);
    expect(within(rows[0]).getByTestId("kept-name")).toHaveTextContent("Dusk");
    expect(rows[0]).toHaveTextContent("theme");
    expect(within(rows[0]).getByTestId("kept-line")).toHaveTextContent("Gone from your account 3 hours ago, kept here");
    expect(within(rows[1]).getByTestId("kept-line")).toHaveTextContent("Gone from your account just now, kept here");
    expect(within(rows[0]).getByTestId("kept-remove")).toHaveTextContent("Remove here too");
    expect(within(rows[0]).getByTestId("kept-write-back")).toHaveTextContent("Write it back");
    expect(screen.getByTestId("waiting-after")).toHaveTextContent("Until you choose, this machine keeps its copy.");
  });

  it("names the style sheet as yours", () => {
    adoptOverview(signedIn({ kept: [{ kind: "style", id: "s", name: "user", at: Date.now() }] }));
    render(ChordAccountTab);
    expect(screen.getByTestId("kept-name")).toHaveTextContent("Your style sheet");
  });

  it("shows them under the changes that wait", () => {
    adoptOverview(signedIn({ waiting: WAITING, kept: KEPT }));
    render(ChordAccountTab);
    const list = screen.getByTestId("account-waiting");
    const order = [...list.querySelectorAll("[data-testid=waiting-row], [data-testid=kept-row]")].map((row) =>
      row.getAttribute("data-testid"),
    );
    expect(order).toEqual(["waiting-row", "waiting-row", "kept-row", "kept-row"]);
    expect(screen.getByTestId("waiting-after")).toHaveTextContent("Copies gone from your account stay here until you choose.");
  });

  it("removes one here, writes one back, and says what was done until the settings close", async () => {
    adoptOverview(signedIn({ kept: KEPT }));
    settings.chordAccount = true;
    const view = render(Settings);
    expect(screen.getByTestId("settings-tab-count")).toHaveTextContent("2");
    await fireEvent.click(within(screen.getAllByTestId("kept-row")[0]).getByTestId("kept-remove"));
    expect(calls).toEqual([]);
    expect(document.activeElement).toBe(screen.getByTestId("kept-cancel"));
    await fireEvent.click(screen.getByTestId("kept-cancel"));
    expect(calls).toEqual([]);
    await fireEvent.click(within(screen.getAllByTestId("kept-row")[0]).getByTestId("kept-remove"));
    await fireEvent.click(screen.getByTestId("kept-confirm"));
    const removed = await screen.findByTestId("kept-answered");
    expect(removed).toHaveTextContent("Dusk is removed here");
    expect(document.activeElement).toBe(within(screen.getByTestId("kept-row")).getByTestId("kept-write-back"));
    await fireEvent.click(screen.getByTestId("kept-write-back"));
    const answered = await screen.findAllByTestId("kept-answered");
    expect(answered.map((row) => row.textContent?.trim())).toEqual(["Dusk is removed here", "Scout is back in your account"]);
    expect(calls).toEqual([
      ["keptRemove", "theme", "t"],
      ["keptWriteBack", "agent", "a"],
    ]);
    expect(screen.getByTestId("waiting-after")).toHaveTextContent("All answered.");
    expect(screen.queryByTestId("settings-tab-count")).toBeNull();
    view.unmount();
    expect(chordAccount.keptAnswered).toEqual([]);
  });

  it("says on its row when an answer did not go through", async () => {
    adoptOverview(signedIn({ kept: [{ kind: "theme", id: "fails", name: "Dusk", at: Date.now() }] }));
    render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("kept-remove"));
    await fireEvent.click(screen.getByTestId("kept-confirm"));
    const error = await screen.findByTestId("kept-error");
    expect(error).toHaveTextContent("It could not be removed here.");
    expect(screen.getByTestId("kept-row")).toBeInTheDocument();
  });
});

describe("the offer over the session", () => {
  it("tells of the changes once, and opens the list", async () => {
    hook.everywhere = true;
    adoptOverview(signedIn({ waiting: WAITING }));
    render(AccountOffer);
    const offer = screen.getByTestId("account-offer");
    expect(offer).toHaveTextContent("2 changes from Mac mini wait for you");
    expect(offer).toHaveTextContent("An agent's description and hooks turned on.");
    await fireEvent.click(screen.getByTestId("account-offer-look"));
    expect(settings.open).toBe(true);
    expect(settings.chordAccount).toBe(true);
    expect(screen.queryByTestId("account-offer")).toBeNull();
  });

  it("goes with Later and stays away for the same changes", async () => {
    hook.everywhere = true;
    adoptOverview(signedIn({ waiting: WAITING }));
    render(AccountOffer);
    await fireEvent.click(screen.getByTestId("account-offer-later"));
    expect(screen.queryByTestId("account-offer")).toBeNull();
    expect(settings.open).toBe(false);
  });
});

describe("names merged, and plugins on elsewhere", () => {
  it("says a name made on two machines apart was merged, until dismissed", async () => {
    adoptOverview(signedIn({ met: [{ kind: "agent", id: "r", name: "Reviewer" }] }));
    render(ChordAccountTab);
    const row = screen.getByTestId("met-row");
    expect(row).toHaveTextContent("Reviewer");
    expect(row).toHaveTextContent("Made on two machines apart, and merged into one.");
    await fireEvent.click(screen.getByTestId("met-dismiss"));
    expect(calls).toEqual([["metDismiss", "agent", "r"]]);
    expect(screen.queryByTestId("account-met")).toBeNull();
  });

  it("offers plugins to install by hand, from where the account says they come", async () => {
    adoptOverview(
      signedIn({
        offeredPlugins: [
          { id: "tools/lint", location: "https://good.example/tools", reference: "main" },
          { id: "own/notes", location: null, reference: null },
        ],
      }),
    );
    render(ChordAccountTab);
    const rows = screen.getAllByTestId("offered-plugin");
    expect(rows[0]).toHaveTextContent("lint");
    expect(rows[0]).toHaveTextContent("https://good.example/tools at main");
    expect(within(rows[1]).queryByTestId("offered-install")).toBeNull();
    expect(within(rows[1]).getByTestId("offered-not-found")).toHaveTextContent(
      "own/notes is not found where Chord can fetch it.",
    );
    await fireEvent.click(within(rows[0]).getByTestId("offered-install"));
    expect(calls).toEqual([["pluginAdd", "https://good.example/tools", "main"]]);
    expect(screen.queryByTestId("offered-error")).toBeNull();
  });

  it("says why a plugin could not be installed", async () => {
    adoptOverview(signedIn({ offeredPlugins: [{ id: "tools/lint", location: "https://bad.example", reference: null }] }));
    render(ChordAccountTab);
    await fireEvent.click(screen.getByTestId("offered-install"));
    expect(await screen.findByTestId("offered-error")).toHaveTextContent("repository not found");
  });
});
