import type { AccountOverview } from "./core";

const key = "chord.hostingAsked";

/** The question belongs to this desktop. An explicit choice to host,
 * including the offer after adding a phone, settles it too. */
export function hostingOffer(account: AccountOverview, open: boolean, another: boolean) {
  if (!account.signedIn || account.signedOutEverywhere !== null || account.keys !== "held") return "wait";
  if (open || account.phone?.status === "added") return "settled";
  if (!another || account.keyUnshown || account.sync.state === "choosing" || account.requests.length || account.answers.length ||
      account.phone?.status === "request" || account.phone?.status === "adding") return "wait";
  return "ask";
}

/** Claim before showing so two windows cannot both ask. */
export async function claimOffer(eligible: () => boolean) {
  function claim() {
    if (!eligible() || localStorage.getItem(key)) return false;
    localStorage.setItem(key, "1");
    return true;
  }
  try {
    return navigator.locks ? await navigator.locks.request(key, claim) : claim();
  } catch {
    // Without durable storage we cannot promise to ask only once.
    return false;
  }
}
