import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import ChordAccountTab from "$lib/components/ChordAccountTab.svelte";
import AccountOffer from "$lib/components/AccountOffer.svelte";
import Settings from "$lib/components/Settings.svelte";
import { SIGNED_OUT, type AccountOverview, type AccountWaiting } from "$lib/core";
import { adoptOverview, chordAccount, reset } from "$lib/chordAccount.svelte";
import { closeSettings, settings } from "$lib/settings.svelte";
import { reset as resetHook, hook } from "$lib/hook.svelte";
import { reset as resetWorkspace } from "$lib/workspace.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));
vi.mock("$lib/persist", () => ({ persist: () => {} }));

const calls: unknown[][] = [];

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => ({
    hookStatus: async () => ({ installed: false, settings: "", events: "" }),
    hookStatusMany: async (projects: string[]) => projects.map(() => ({ installed: false, settings: "", events: "" })),
    accountOverview: async () => SIGNED_OUT,
    accountMachines: async () => [],
    accountApprove: async (kind: string, id: string) => {
      calls.push(["approve", kind, id]);
      return without(kind, id);
    },
    accountDecline: async (kind: string, id: string) => {
      calls.push(["decline", kind, id]);
      return without(kind, id);
    },
  }),
}));

function without(kind: string, id: string): AccountOverview {
  const overview = chordAccount.overview;
  return { ...overview, waiting: overview.waiting.filter((item) => item.kind !== kind || item.id !== id) };
}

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
  return { ...SIGNED_OUT, signedIn: true, login: "maja-lind", keys: "held", sync: { state: "running" }, lastSynced: Date.now(), ...fields };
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
