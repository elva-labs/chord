import { describe, expect, it } from "vitest";
import { SIGNED_OUT, type AccountOverview } from "$lib/core";
import { askNotHere, askShows, welcomeOpening } from "$lib/welcomeAsk";

const read = (over: Partial<AccountOverview> = {}): AccountOverview => ({
  ...SIGNED_OUT,
  loaded: true,
  ...over,
});

describe("the account's ask in the welcome", () => {
  it("shows at a fresh install, once the account is read as signed out", () => {
    const opening = welcomeOpening("?ask", true);
    expect(opening).toEqual({ again: false, ask: true, news: false });
    expect(askShows(opening, { ...SIGNED_OUT, loaded: false })).toBe(false);
    expect(askShows(opening, read())).toBe(true);
  });

  it("shows alone to an existing user after the update", () => {
    const opening = welcomeOpening("?ask&new", true);
    expect(opening).toEqual({ again: false, ask: true, news: true });
    expect(askShows(opening, read())).toBe(true);
  });

  it("shows at a launch that found no agent while it is due", () => {
    expect(welcomeOpening("?again&ask", true)).toEqual({
      again: true,
      ask: true,
      news: false,
    });
  });

  it("does not show to a machine signed in, or one that cannot sign in", () => {
    const opening = welcomeOpening("?ask", true);
    expect(askShows(opening, read({ signedIn: true }))).toBe(false);
    expect(askShows(opening, read({ noKeychain: true }))).toBe(false);
  });

  it("does not show when the keychain could not be read", () => {
    const opening = welcomeOpening("?ask", true);
    expect(askNotHere(read({ unreadable: true }))).toBe(true);
    expect(askShows(opening, read({ unreadable: true }))).toBe(false);
  });

  it("is not settled either way while the account is unread", () => {
    expect(askNotHere({ ...SIGNED_OUT, loaded: false, signedIn: true })).toBe(false);
    expect(askNotHere(read())).toBe(false);
  });

  it("does not show once put off, which the core says by leaving it out", () => {
    for (const search of ["", "?again"]) {
      const opening = welcomeOpening(search, true);
      expect(opening.ask).toBe(false);
      expect(askShows(opening, read())).toBe(false);
    }
  });

  it("does not show in a build without the account, whatever the core says", () => {
    for (const search of ["?ask", "?ask&new", "?again&ask"]) {
      const opening = welcomeOpening(search, false);
      expect(opening.ask).toBe(false);
      expect(opening.news).toBe(false);
      expect(askShows(opening, read())).toBe(false);
    }
    expect(welcomeOpening("?again&ask", false).again).toBe(true);
  });
});
