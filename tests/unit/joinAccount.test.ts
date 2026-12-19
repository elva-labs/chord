import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import JoinAccount from "$lib/components/JoinAccount.svelte";
import { SIGNED_OUT, type AccountClash, type AccountOverview } from "$lib/core";
import { adoptOverview, chordAccount, openJoining, reset } from "$lib/chordAccount.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));

const calls: unknown[][] = [];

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
    accountMachines: async () => [
      { id: "air", label: "MacBook Air", platform: "macos", version: "1", registered: 0, lastSeen: 0, current: true },
    ],
    accountChoose: async (side: string, kept: unknown[]) => {
      calls.push(["choose", side, kept]);
      return { ...chordAccount.overview, sync: { state: "running" } };
    },
  }),
}));

const CLASH: AccountClash = {
  kind: "agent",
  id: "r",
  name: "Reviewer",
  here: { title: "Reviewer", description: "You review a change.\nPoint out style problems as well as bugs." },
  account: { title: "Reviewer", description: "You review a change.\nLeave style to the formatter." },
};

function choosing(kinds: string[], clashes: AccountClash[]): AccountOverview {
  return {
    ...SIGNED_OUT,
    signedIn: true,
    seq: 1,
    login: "maja-lind",
    machineName: "MacBook Air",
    keys: "held",
    sync: { state: "choosing", kinds, clashes },
  };
}

beforeEach(() => {
  reset();
  calls.length = 0;
});

describe("the joining dialog", () => {
  it("asks which settings go on, the account's picked, then the names, then answers", async () => {
    adoptOverview(choosing(["look", "key-chords", "prefs"], [CLASH]));
    openJoining();
    render(JoinAccount);
    const dialog = screen.getByTestId("join-account");
    expect(dialog).toHaveTextContent("Which settings go on?");
    expect(dialog).toHaveTextContent("This machine has its own look, key chords and preferences, and so does your account.");
    const sides = screen.getAllByTestId("join-side");
    expect(sides[0]).toHaveAttribute("aria-checked", "true");
    expect(sides[0]).toHaveTextContent("This machine's are kept aside here, unused.");
    expect(sides[0]).not.toHaveTextContent("30 days");
    expect(screen.getByTestId("join-kept")).toHaveTextContent("kept from both");
    await fireEvent.click(sides[1]);
    expect(screen.getAllByTestId("join-side")[1]).toHaveAttribute("aria-checked", "true");

    await fireEvent.click(screen.getByTestId("join-continue"));
    expect(screen.getByTestId("join-account")).toHaveAttribute("data-page", "names");
    const clash = screen.getByTestId("join-clash");
    expect(within(clash).getByTestId("join-clash-here")).toHaveTextContent("Point out style problems");
    expect(within(clash).getByTestId("join-clash-account")).toHaveTextContent("Leave style to the formatter.");
    const keeps = within(clash).getAllByTestId("join-keep");
    expect(keeps.map((keep) => keep.textContent)).toEqual(["Keep both", "This machine's", "The account's"]);
    expect(keeps[0]).toHaveAttribute("aria-checked", "true");
    expect(await within(clash).findByText('This machine\'s becomes "Reviewer (MacBook Air)"')).toBeInTheDocument();
    await fireEvent.click(keeps[2]);
    expect(within(clash).getByTestId("join-hint")).toHaveTextContent("This machine's is set aside");

    await fireEvent.click(screen.getByTestId("join-back"));
    expect(screen.getByTestId("join-account")).toHaveAttribute("data-page", "settings");
    await fireEvent.click(screen.getByTestId("join-continue"));
    await fireEvent.click(screen.getByTestId("join-continue"));
    expect(calls).toEqual([["choose", "thisMachine", [{ kind: "agent", id: "r", keep: "account", account: CLASH.account }]]]);
  });

  it("is the names alone when no settings differ", async () => {
    adoptOverview(choosing([], [CLASH]));
    openJoining();
    render(JoinAccount);
    expect(screen.getByTestId("join-account")).toHaveAttribute("data-page", "names");
    expect(screen.queryByTestId("join-back")).toBeNull();
    await fireEvent.click(screen.getByTestId("join-continue"));
    expect(calls).toEqual([["choose", "account", [{ kind: "agent", id: "r", keep: "both", account: CLASH.account }]]]);
  });

  it("is the settings alone when no names clash, and Not now leaves it for later", async () => {
    adoptOverview(choosing(["prefs"], []));
    openJoining();
    render(JoinAccount);
    expect(screen.getByTestId("join-account")).toHaveAttribute("data-page", "settings");
    await fireEvent.click(screen.getByTestId("join-later"));
    expect(chordAccount.joining).toBe(false);
    expect(calls).toEqual([]);
  });
});
