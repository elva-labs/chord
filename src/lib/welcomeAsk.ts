/**
 * When the welcome asks the user to sign in to a Chord account.
 *
 * The core says, in the welcome's address, why the welcome opened and
 * whether the ask is still due: it is due until the user signs in or puts
 * it off once, and the core keeps that apart from the welcome being gone
 * through, so a machine that went through the welcome before the account
 * existed is asked once all the same. The window shows the ask only in a
 * build that shows the account, and only to a machine the account says is
 * signed out and can sign in; a keychain that could not be read says
 * nothing either way, so it is not asked.
 *
 * The account shows in a build made with `VITE_CHORD_ACCOUNT=1`, and in a
 * dev build. The core reopens the welcome for the ask only in a build made
 * with the flag, so an existing user's ask is tried in such a build.
 */
import type { AccountOverview } from "$lib/core";

export interface WelcomeOpening {
  /** A later launch that found no agent. */
  again: boolean;
  /** The account's ask is due and this build shows the account. */
  ask: boolean;
  /** A machine that went through the welcome before, opened for the ask
      alone. */
  news: boolean;
}

/** Why the welcome opened, from its address, in a build that shows the
    account or not. */
export function welcomeOpening(
  search: string,
  accountShown: boolean,
): WelcomeOpening {
  const params = new URLSearchParams(search);
  const ask = accountShown && params.has("ask");
  return { again: params.has("again"), ask, news: ask && params.has("new") };
}

/** Whether the account, once read, says the ask is not for this machine:
    it has no keychain to sign in with, its keychain could not be read, or
    it is signed in. */
export function askNotHere(overview: AccountOverview): boolean {
  return (
    overview.loaded &&
    (overview.noKeychain || overview.unreadable || overview.signedIn)
  );
}

/** Whether the ask shows, once the account has been read as signed out. */
export function askShows(
  opening: WelcomeOpening,
  overview: AccountOverview,
): boolean {
  return opening.ask && overview.loaded && !askNotHere(overview);
}
