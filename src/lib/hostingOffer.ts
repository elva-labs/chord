import type { AccountOverview } from "$lib/core";

/** The question belongs to this account on this desktop. An explicit choice to host,
 * including the offer after adding a phone, settles it too. */
export function hostingOffer(account: AccountOverview, open: boolean, another: boolean, answered = false) {
  if (!account.signedIn || account.signedOutEverywhere !== null || account.keys !== "held") return "wait";
  if (answered || open || account.phone?.status === "added") return "settled";
  if (!another || account.keyUnshown || account.sync.state === "choosing" || account.requests.length || account.answers.length ||
      account.phone?.status === "request" || account.phone?.status === "adding") return "wait";
  return "ask";
}
