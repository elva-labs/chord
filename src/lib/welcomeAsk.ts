/**
 * When the welcome asks the user to sign in to a Chord account.
 *
 * The core says, in the welcome's address, why the welcome opened and
 * whether the ask is still due: it is due until the user signs in or puts
 * it off once, and the core keeps that apart from the welcome being gone
 * through, so a machine that went through the welcome before the account
 * existed is asked once all the same. The window shows the ask only in a
 * build that shows the account, and only to a machine the account says is
 * signed out and can sign in.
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

/** Whether the ask shows, once the account has been read: not while it is
    unread, not on a machine without a keychain to sign in with, and not
    on one signed in. */
export function askShows(
  opening: WelcomeOpening,
  overview: AccountOverview,
): boolean {
  return (
    opening.ask && overview.loaded && !overview.noKeychain && !overview.signedIn
  );
}
