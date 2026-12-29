import { core, type ElsewhereSession } from "$lib/core";
import { switches } from "$lib/switches.svelte";
import { openOnOf } from "$lib/openable";

type Source = {
  host: string;
  /** The device it is held for, where this machine sends it. */
  target?: string;
  /** That device said it takes in the messages of phones as such. This
      machine says so for itself. */
  takesMessages?: boolean;
  claim: string;
  waiting: boolean;
  now: boolean;
  cancelled: boolean;
};

export const sources = $state<Record<string, Source>>({});
const wake = new Map<string, () => void>();
const renewals = new Map<string, ReturnType<typeof setTimeout>>();

/** The source gives up a hold it hears nothing about for 90 seconds, so
    one renewal that fails is made again well before that. */
const RENEW_EVERY = 30_000;
const RENEW_AGAIN = 5_000;

const named = (token: string, { claim, target, takesMessages }: Source) =>
  ({ token, claim, ...(target === undefined ? {} : { target }), ...(takesMessages ? { takesMessages } : {}) });

function renew(token: string, source: Source, wait = RENEW_EVERY): void {
  if (sources[token] !== source || source.cancelled) return;
  renewals.set(token, setTimeout(async () => {
    const reply = await core().sessionHold(source.host, { ...named(token, source), renew: true }).catch(() => null);
    if (!reply) renew(token, source, RENEW_AGAIN);
    else if (reply.state === "held") renew(token, source);
  }, wait));
}

export function moveNow(token: string): void {
  if (sources[token]) sources[token].now = true;
  wake.get(token)?.();
}

export function cancelHold(token: string): void {
  if (sources[token]) sources[token].cancelled = true;
  wake.get(token)?.();
}

/** Older sources report upload failures like lost polls and start again
    on the next poll. Count errors across uploads under one claim. */
const POLL_ERRORS = 5;

export class HoldFailure extends Error {
  constructor(reason: string) {
    super(reason.replace(/^./, first => first.toUpperCase()));
  }
}

/** Check before a clone. A renewal of a new claim cannot start a hold
    on an older source, which rejects the request. */
export async function checkSource(token: string, host: string, target?: string): Promise<void> {
  const reply = await core().sessionHold(host, { token, target, claim: crypto.randomUUID(), check: true, renew: true, reportsFailure: true })
    .catch(error => {
      if (target !== undefined) throw error;
      return null;
    });
  if (reply?.state === "failed") throw new HoldFailure(reply.reason);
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
    A failure after connecting leaves the result to the account. */
export async function holdSource(one: ElsewhereSession, cancelled: () => boolean): Promise<string | undefined> {
  const offered = openOnOf(one);
  if (offered?.kind === "looking") throw new Error("Still looking for this machine.");
  if (offered?.kind !== "open") throw new Error("The other machine must be awake and reachable.");
  const { host } = await core().relayOpen(offered.device);
  return holdOn(one.token, host, undefined, cancelled);
}

/** Holds the session `token` on the machine of `host` until it is offered,
    for this machine or for the device `target`, which said whether it
    takes in the messages of phones. */
export async function holdOn(
  token: string,
  host: string,
  target: string | undefined,
  cancelled: () => boolean,
  takesMessages = false,
  takesNotes?: boolean,
  takesCommandResults = false,
): Promise<string | undefined> {
  sources[token] = {
    host,
    ...(target === undefined ? {} : { target }),
    ...(takesMessages ? { takesMessages } : {}),
    claim: crypto.randomUUID(),
    waiting: false,
    now: false,
    cancelled: false,
  };
  const source = sources[token];
  let uploading = false;
  let failed = 0;
  let uploadErrors = 0;
  while (!cancelled() && !source.cancelled) {
    let result;
    try {
      result = await core().sessionHold(host, { ...named(token, source), now: source.now,
        reportsFailure: true, takesCommandResults: target === undefined || takesCommandResults, takesNotes: target === undefined ? switches.notes : takesNotes });
    } catch (error) {
      // A lost poll can be retried under the same claim.
      const errors = uploading ? ++uploadErrors : ++failed;
      if (!uploading && !source.waiting) throw error;
      if (errors >= POLL_ERRORS) throw new HoldFailure(error instanceof Error ? error.message : String(error));
      await nextPoll(token);
      continue;
    }
    failed = 0;
    if (result.state === "failed") throw new HoldFailure(result.reason);
    if (result.reportsFailure) uploadErrors = 0;
    if (result.state === "legacy") {
      delete sources[token];
      throw new Error("The other machine needs a newer Chord.");
    }
    if (result.state === "held") {
      source.waiting = false;
      renew(token, source);
      return source.claim;
    }
    uploading = result.state === "uploading";
    if (!uploading && result.state !== "waiting") throw new Error("The session is no longer on this machine.");
    source.waiting = !uploading;
    if (!source.cancelled) await nextPoll(token);
  }
  return undefined;
}

function letGo(token: string): Source | undefined {
  const source = sources[token];
  clearTimeout(renewals.get(token));
  renewals.delete(token);
  delete sources[token];
  return source;
}

export async function releaseSource(token: string, cancel: boolean): Promise<void> {
  const source = letGo(token);
  if (source !== undefined && cancel) {
    // When the reply is lost the source still resolves its mark against the account.
    await core().sessionHold(source.host, { ...named(token, source), cancel: true }).catch(() => {});
  }
}

/** Asks the account whether the session `token`, sent from `project` under
    `claim` for the device `target`, is there or here. Fails while the
    account does not say. */
export async function askedWhere(token: string, project: string, claim: string, target: string): Promise<"moved" | "released"> {
  const { state } = await core().sessionHold(project, { token, claim, target, cancel: true });
  return state === "moved" ? "moved" : "released";
}

/** Ends the hold of a session this machine sends. Answers how to ask
    whether it went, which fails while the account does not say; null where
    nothing was held. */
export function endHold(token: string): (() => Promise<"moved" | "released">) | null {
  const source = letGo(token);
  if (source === undefined) return null;
  return async () => {
    const { state } = await core().sessionHold(source.host, { ...named(token, source), cancel: true });
    return state === "moved" ? "moved" : "released";
  };
}
