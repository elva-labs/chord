import { core, type ElsewhereSession } from "$lib/core";
import { openOnOf } from "$lib/openOn.svelte";

type Source = {
  host: string;
  claim: string;
  waiting: boolean;
  now: boolean;
  cancelled: boolean;
};

export const sources = $state<Record<string, Source>>({});
const wake = new Map<string, () => void>();
const renewals = new Map<string, ReturnType<typeof setTimeout>>();

function renew(token: string, source: Source): void {
  if (sources[token] !== source || source.cancelled) return;
  renewals.set(token, setTimeout(async () => {
    const reply = await core().sessionHold(source.host, { token, claim: source.claim, renew: true }).catch(() => null);
    if (reply?.state === "held") renew(token, source);
  }, 30_000));
}

export function moveNow(token: string): void {
  if (sources[token]) sources[token].now = true;
  wake.get(token)?.();
}

export function cancelHold(token: string): void {
  if (sources[token]) sources[token].cancelled = true;
  wake.get(token)?.();
}

function nextPoll(token: string): Promise<void> {
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      wake.delete(token);
      resolve();
    };
    const timer = setTimeout(done, 500);
    wake.set(token, done);
  });
}

/** Answers the claim the source offered the session under.
    Only an unreachable machine uses the last copy without a live check.
    A failure after connecting leaves the result to the account. */
export async function holdSource(one: ElsewhereSession, cancelled: () => boolean): Promise<string | undefined> {
  const offered = openOnOf(one);
  if (offered?.kind === "looking") throw new Error("Still looking for this machine.");
  if (offered?.kind !== "open") return undefined;
  const { token } = one;
  const { host } = await core().relayOpen(offered.device);
  sources[token] = { host, claim: crypto.randomUUID(), waiting: false, now: false, cancelled: false };
  const source = sources[token];
  while (!cancelled() && !source.cancelled) {
    const result = await core().sessionHold(host, { token, claim: source.claim, now: source.now });
    if (result.state === "legacy") {
      delete sources[token];
      return undefined;
    }
    if (result.state === "held") {
      source.waiting = false;
      renew(token, source);
      return source.claim;
    }
    if (result.state !== "waiting") throw new Error("The session is no longer on this machine.");
    source.waiting = true;
    if (!source.cancelled) await nextPoll(token);
  }
  return undefined;
}

export async function releaseSource(token: string, cancel: boolean): Promise<void> {
  const source = sources[token];
  if (!source) return;
  clearTimeout(renewals.get(token));
  renewals.delete(token);
  delete sources[token];
  if (cancel) {
    // When the reply is lost the source still resolves its mark against the account.
    await core().sessionHold(source.host, { token, claim: source.claim, cancel: true }).catch(() => {});
  }
}
