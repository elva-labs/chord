import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/svelte";
import ChordAccountMark from "$lib/components/ChordAccountMark.svelte";
import { SIGNED_OUT, type AccountOverview } from "$lib/core";
import { adoptOverview, chordAccount, reset, UPDATE_URL } from "$lib/chordAccount.svelte";
import { settings } from "$lib/settings.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));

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
    accountSignIn: async () => {
      calls.push(["signIn"]);
      return told({ ...SIGNED_OUT, signingIn: true });
    },
    accountSignInCancel: async () => {
      calls.push(["cancel"]);
    },
    openUrl: async (url: string) => {
      calls.push(["openUrl", url]);
    },
    accountRequestApprove: async (pairing: string, code: string) => {
      calls.push(["approve", pairing, code]);
      return told({
        ...chordAccount.overview,
        requests: [],
        answers: [{ pairing, state: "waiting", label: null, suggestNewKey: false }],
      });
    },
    accountRequestNotMe: async (pairing: string) => {
      calls.push(["notMe", pairing]);
      return told({
        ...chordAccount.overview,
        requests: [],
        answers: [{ pairing, state: "notMe", label: null, suggestNewKey: false }],
      });
    },
    accountAnswerDismiss: async (pairing: string) => {
      calls.push(["dismiss", pairing]);
      return told({ ...chordAccount.overview, answers: [] });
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

beforeEach(() => {
  reset();
  calls.length = 0;
  settings.open = false;
  settings.chordAccount = false;
});

describe("the account's mark", () => {
  it("is a plain disc until the core read the keychain", () => {
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark-blank")).toBeInTheDocument();
    expect(screen.queryByTestId("account-mark-person")).toBeNull();
  });

  it("is a person in outline with no words signed out", () => {
    adoptOverview(told(SIGNED_OUT));
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark-person")).toBeInTheDocument();
    expect(screen.queryByTestId("account-mark-words")).toBeNull();
    expect(screen.queryByTestId("account-mark-picture")).toBeNull();
  });

  it("is the picture, or the initials, with no words while all is well", () => {
    adoptOverview(signedIn());
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark-picture")).toHaveTextContent("ML");
    expect(screen.queryByTestId("account-mark-words")).toBeNull();
    expect(screen.getByTestId("account-mark")).toHaveAttribute("data-tone", "none");
  });

  it("draws the GitHub picture where there is one", () => {
    adoptOverview(signedIn({ picture: "https://avatars.example/maja.png" }));
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark-picture").querySelector("img")).toHaveAttribute(
      "src",
      "https://avatars.example/maja.png",
    );
  });

  it("greys the picture offline", () => {
    adoptOverview(signedIn({ sync: { state: "waiting", until: Date.now(), reason: "offline", error: "" } }));
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark").querySelector(".badge")).toHaveClass("offline");
  });

  it("keeps the count of changes waiting beside another state's words", () => {
    const item = { kind: "agent", id: "a", name: "a", from: null, fromLabel: null, at: null, incoming: {}, here: {}, changed: [], digest: "x" };
    adoptOverview(signedIn({ signInRanOut: true, waiting: [item] }));
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark-words")).toHaveTextContent("Sign in again");
    expect(screen.getByTestId("account-mark-count")).toHaveTextContent("1 to approve");
  });

  it("turns while it syncs, with no words", () => {
    adoptOverview(signedIn({ lastSynced: null }));
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark-ring")).toBeInTheDocument();
    expect(screen.queryByTestId("account-mark-words")).toBeNull();
  });

  it("has words when sync is not happening or something waits", async () => {
    const cases: [Partial<AccountOverview>, string, string][] = [
      [{ sync: { state: "waiting", until: Date.now(), reason: "offline", error: "" } }, "Offline", "quiet"],
      [{ signInRanOut: true }, "Sign in again", "warn"],
      [{ newerKinds: ["agent"] }, "Update to sync", "warn"],
      [
        {
          waiting: [
            { kind: "agent", id: "a", name: "a", from: null, fromLabel: null, at: null, incoming: {}, here: {}, changed: [], digest: "x" },
            { kind: "team", id: "b", name: "b", from: null, fromLabel: null, at: null, incoming: {}, here: {}, changed: [], digest: "y" },
          ],
        },
        "2 to approve",
        "accent",
      ],
    ];
    const { rerender } = render(ChordAccountMark);
    for (const [fields, words, tone] of cases) {
      adoptOverview(signedIn(fields));
      await rerender({});
      expect(screen.getByTestId("account-mark-words")).toHaveTextContent(words);
      expect(screen.getByTestId("account-mark")).toHaveAttribute("data-tone", tone);
    }
  });
});

describe("the account's popover", () => {
  it("offers to sign in when signed out", async () => {
    adoptOverview(told(SIGNED_OUT));
    render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    expect(screen.getByTestId("account-popover-name")).toHaveTextContent("Not signed in");
    expect(screen.getByTestId("account-popover")).toHaveTextContent("Chord account, optional");
    await fireEvent.click(screen.getByTestId("account-popover-sign-in"));
    expect(calls).toEqual([["signIn"]]);
  });

  it("offers to cancel a sign-in under way", async () => {
    adoptOverview(told({ ...SIGNED_OUT, signingIn: true }));
    render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    expect(screen.getByTestId("account-popover-name")).toHaveTextContent("Signing in");
    await fireEvent.click(screen.getByTestId("account-popover-cancel"));
    expect(calls).toEqual([["cancel"]]);
  });

  it("says who and where the sync stands, with the settings and sign-out", async () => {
    adoptOverview(signedIn());
    render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    expect(screen.getByTestId("account-popover-name")).toHaveTextContent("maja-lind");
    expect(screen.getByTestId("account-popover-login")).toHaveTextContent("maja-lind on GitHub");
    expect(screen.getByTestId("account-popover-state")).toHaveTextContent("Up to date");
    expect(screen.getByTestId("account-popover-state")).toHaveTextContent("Synced 2 min ago");
    expect(screen.getByTestId("account-popover-settings")).toHaveTextContent("Account settings⌘,");
  });

  it("names the account by its GitHub name where it has one", async () => {
    adoptOverview(signedIn({ name: "Maja Lind" }));
    render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    expect(screen.getByTestId("account-popover-name")).toHaveTextContent("Maja Lind");
    expect(screen.getByTestId("account-popover-login")).toHaveTextContent("maja-lind on GitHub");
  });

  it("opens the settings on the Chord account tab", async () => {
    adoptOverview(signedIn());
    render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    await fireEvent.click(screen.getByTestId("account-popover-settings"));
    expect(settings).toMatchObject({ open: true, chordAccount: true });
    expect(screen.queryByTestId("account-popover")).toBeNull();
    expect(chordAccount.signOutAsked).toBe(false);
  });

  it("signs out by opening the question on the Chord account tab", async () => {
    adoptOverview(signedIn());
    render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    await fireEvent.click(screen.getByTestId("account-popover-sign-out"));
    expect(settings).toMatchObject({ open: true, chordAccount: true });
    expect(chordAccount.signOutAsked).toBe(true);
  });

  it("offers the way out of a state that has one", async () => {
    adoptOverview(signedIn({ signInRanOut: true }));
    const { rerender } = render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    expect(screen.getByTestId("account-popover-body")).toHaveTextContent("Your sign-in on this machine has run out.");
    await fireEvent.click(screen.getByTestId("account-popover-action"));
    expect(calls).toEqual([["signIn"]]);
    // Signing in again leaves the popover up to say how it goes.
    expect(screen.getByTestId("account-popover")).toBeInTheDocument();

    adoptOverview(signedIn({ newerKinds: ["workflow"] }));
    await rerender({});
    expect(screen.getByTestId("account-popover-state")).toHaveTextContent("Agents and preferences are paused");
    await fireEvent.click(screen.getByTestId("account-popover-action"));
    expect(calls.at(-1)).toEqual(["openUrl", UPDATE_URL]);
  });

  it("says plainly a machine with no keys is not set up", async () => {
    adoptOverview(signedIn({ keys: "notHere", sync: { state: "off" } }));
    render(ChordAccountMark);
    expect(screen.getByTestId("account-mark-words")).toHaveTextContent("Not set up");
    await fireEvent.click(screen.getByTestId("account-mark"));
    expect(screen.getByTestId("account-popover-state")).toHaveTextContent("Not set up on this machine");
    expect(screen.getByTestId("account-popover-body")).toHaveTextContent("not set up on this one yet");
    expect(screen.getByTestId("account-popover-action")).toHaveTextContent("Set up");
    await fireEvent.click(screen.getByTestId("account-popover-action"));
    expect(chordAccount.setUp).toBe(true);
    expect(screen.queryByTestId("account-popover")).toBeNull();
  });

  it("goes away on Escape", async () => {
    adoptOverview(signedIn());
    render(ChordAccountMark);
    await fireEvent.click(screen.getByTestId("account-mark"));
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("account-popover")).toBeNull();
  });

  describe("a machine asking to join", () => {
    const request = {
      pairing: "p1",
      platform: "macos",
      version: "1.0.0",
      created: Math.floor(Date.now() / 1000),
      expires: Math.floor(Date.now() / 1000) + 600,
    };

    it("says so beside the mark, and asks for the code with Approve off until six digits", async () => {
      adoptOverview(signedIn({ requests: [request] }));
      render(ChordAccountMark);
      expect(screen.getByTestId("account-mark-words")).toHaveTextContent("A machine asks to join");
      expect(screen.getByTestId("account-mark")).toHaveAttribute("data-tone", "accent");
      if (screen.queryByTestId("account-popover") === null) await fireEvent.click(screen.getByTestId("account-mark"));
      expect(screen.getByTestId("account-request-line")).toHaveTextContent("macOS · Chord 1.0.0 · Asked just now");
      const field = screen.getByTestId("account-request-code") as HTMLInputElement;
      const approve = screen.getByTestId("account-request-approve");
      await fireEvent.input(field, { target: { value: "48291" } });
      expect(field.value).toBe("482 91");
      expect(approve).toBeDisabled();
      await fireEvent.input(field, { target: { value: "482913" } });
      expect(field.value).toBe("482 913");
      expect(approve).toBeEnabled();
      await fireEvent.click(approve);
      expect(calls).toEqual([["approve", "p1", "482913"]]);
      expect(await screen.findByTestId("account-answer")).toHaveAttribute("data-state", "waiting");
    });

    it("opens by itself without taking the keyboard, nor Escape, until a click in it", async () => {
      const outside = document.createElement("textarea");
      document.body.append(outside);
      try {
        outside.focus();
        render(ChordAccountMark);
        adoptOverview(signedIn({ requests: [request] }));
        expect(await screen.findByTestId("account-popover")).toBeInTheDocument();
        await new Promise((done) => setTimeout(done, 0));
        expect(document.activeElement).toBe(outside);
        const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
        outside.dispatchEvent(escape);
        expect(escape.defaultPrevented).toBe(false);
        expect(screen.getByTestId("account-popover")).toBeInTheDocument();
        await fireEvent.click(screen.getByTestId("account-request"));
        expect(document.activeElement).toBe(screen.getByTestId("account-request-code"));
        await fireEvent.keyDown(window, { key: "Escape" });
        expect(screen.queryByTestId("account-popover")).toBeNull();
      } finally {
        outside.remove();
      }
    });

    it("holds a request that came while the window was in the background until it is in front", async () => {
      const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
      try {
        render(ChordAccountMark);
        adoptOverview(signedIn({ requests: [request] }));
        await new Promise((done) => setTimeout(done, 0));
        expect(screen.queryByTestId("account-popover")).toBeNull();
        focus.mockReturnValue(true);
        await fireEvent.focus(window);
        expect(await screen.findByTestId("account-popover")).toBeInTheDocument();
      } finally {
        focus.mockRestore();
      }
    });

    it("turns it away with Not me, then points at GitHub", async () => {
      adoptOverview(signedIn({ requests: [request] }));
      render(ChordAccountMark);
      if (screen.queryByTestId("account-popover") === null) await fireEvent.click(screen.getByTestId("account-mark"));
      await fireEvent.click(screen.getByTestId("account-request-not-me"));
      expect(await screen.findByTestId("account-answer-title")).toHaveTextContent(
        "Someone else signed in to your GitHub account",
      );
      const buttons = screen.getAllByTestId("account-answer-button");
      expect(buttons.map((button) => button.textContent)).toEqual(["Close", "Open GitHub"]);
      await fireEvent.click(buttons[1]);
      expect(calls.at(-1)).toEqual(["openUrl", "https://github.com/settings/security"]);
      await fireEvent.click(buttons[0]);
      expect(calls.at(-1)).toEqual(["dismiss", "p1"]);
      expect(screen.queryByTestId("account-popover")).toBeNull();
    });
  });
});
