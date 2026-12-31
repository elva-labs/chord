import { sayError } from "$lib/flash.svelte";
import { core, type SecretRequest, type SecretsChanged } from "$lib/core";
import { harnessName } from "$lib/harness.svelte";
import { linkOf } from "$lib/integrated.svelte";
import { hostOf, machineName } from "$lib/remote.svelte";
import { SECRET_NAME } from "$lib/secretText";
import { byToken, type Session } from "$lib/sessions.svelte";

/**
 * The secrets the sessions hold, by name only, and the agents' asks for
 * one that wait on the user.
 *
 * A value lives in the memory of the core that runs its session and
 * nowhere in the window: the card that takes it hands it to the core and
 * clears its field, and nothing here, in an event or in a log ever holds
 * it. What the window keeps is which names each session holds, by the
 * session's token, as the core says after a give, a forget, or the
 * session's end, and read whole from each machine at start and when a
 * machine comes back.
 *
 * An ask stays until it is answered, the core cancels it (it ran out of
 * time, its name was forgotten, or its session ended), or the core
 * refuses an answer to it as over.
 */

/** An agent's ask for a secret, as it waits on the user. */
export interface SecretAsk {
  request: SecretRequest;
  /** An answer is on its way to the core. */
  answering: boolean;
  /** Why the core refused the last answer, in its words. */
  error: string | null;
  /** When it came, for the order it is taken in. */
  at: number;
}

export const secrets = $state({
  /** The names each session holds, sorted, by the session's token. */
  held: {} as Record<string, string[]>,
  /** The asks that wait on the user, oldest first. */
  asks: [] as SecretAsk[],
});

/** An ask came. One with a name no variable could have is left alone,
    as is one already waiting. */
export function requested(request: SecretRequest) {
  if (!SECRET_NAME.test(request.name)) return;
  if (secrets.asks.some((ask) => ask.request.id === request.id)) return;
  secrets.asks.push({ request, answering: false, error: null, at: Date.now() });
}

/** An ask ended without the user: its card goes. */
export function cancelled(id: string) {
  secrets.asks = secrets.asks.filter((ask) => ask.request.id !== id);
}

/** A session's names changed. */
export function changed(change: SecretsChanged) {
  const names = [...new Set(change.names)].sort();
  if (names.length === 0) delete secrets.held[change.session];
  else secrets.held[change.session] = names;
}

/** The names a session holds secrets under, sorted; none for a session
    that holds none. */
export function heldBy(token: string | null): string[] {
  return token === null ? [] : (secrets.held[token] ?? []);
}

/** The asks for a session's secrets, oldest first. */
export function asksFor(token: string): SecretAsk[] {
  return secrets.asks.filter((ask) => ask.request.session === token);
}

/** Whether an ask for a secret waits on the user for this session. */
export function secretWaits(token: string): boolean {
  return secrets.asks.some((ask) => ask.request.session === token);
}

/** The machine an ask's value would go to, by the name the window shows
    it, or null for this one. */
export function remoteOf(cwd: string): string | null {
  const host = hostOf(cwd);
  return host === null ? null : machineName(host);
}

/** The path a session's own calls to the core are routed by: its
    project's, which names its machine. */
export function routeOf(session: Session): string {
  return session.project;
}

/** How long the window waits on a core to check text for the values a
    session holds before it gives up on the check. */
export const SWAP_WAIT_MS = 5000;

/** The start of a core's error for a method it does not have. */
const NO_SUCH_METHOD = "no such method";

/** Text as the core gave it back, with the names whose values it put
    as placeholders; "unknown" where the core does not have the check, as
    one on a machine older than secrets; "failed" where the check could
    not be asked or was not answered in time. */
export type Swapped = { text: string; names: string[] } | "unknown" | "failed";

/** Asks the core that runs a session for text with every value the
    session holds put as its placeholder. */
export async function swapSecrets(session: Session, text: string, wait: number = SWAP_WAIT_MS): Promise<Swapped> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<"failed">((resolve) => {
    timer = setTimeout(() => resolve("failed"), wait);
  });
  try {
    return await Promise.race([core().secretSwap(routeOf(session), session.token, text), late]);
  } catch (error) {
    const said = (error instanceof Error ? error.message : String(error)).replace(/^Error:\s*/, "");
    return said.startsWith(NO_SUCH_METHOD) ? "unknown" : "failed";
  } finally {
    clearTimeout(timer);
  }
}

/** The name the asking agent goes by, such as Claude. */
export function askerName(ask: SecretAsk): string {
  const row = byToken(ask.request.session);
  return row === null ? "An agent" : harnessName(row.agent);
}

/**
 * The user's answer: the value, or null for "Don't give it". The value
 * goes to the core and is held nowhere here. True once the core took it;
 * the ask then goes. A refusal is kept on the ask for its card to say,
 * and an ask the core says is over goes as well.
 */
export async function answerSecret(ask: SecretAsk, value: string | null): Promise<boolean> {
  const id = ask.request.id;
  const waiting = secrets.asks.find((each) => each.request.id === id);
  if (waiting === undefined || waiting.answering) return false;
  waiting.answering = true;
  waiting.error = null;
  try {
    await core().secretGive(id, ask.request.cwd, value);
    cancelled(id);
    return true;
  } catch (error) {
    const said = error instanceof Error ? error.message : String(error);
    if (said === "This ask has ended.") {
      cancelled(id);
      sayError(said);
      return false;
    }
    const now = secrets.asks.find((each) => each.request.id === id);
    if (now !== undefined) {
      now.answering = false;
      now.error = said;
    }
    return false;
  }
}

/**
 * Forgets a secret a session holds: the core drops the value, and the
 * session's conversation, where Chord draws it, gets a line saying when.
 */
export async function forgetSecret(session: Session, name: string): Promise<void> {
  try {
    await core().secretForget(routeOf(session), session.token, name);
  } catch {
    return;
  }
  const left = heldBy(session.token).filter((held) => held !== name);
  changed({ session: session.token, names: left });
  linkOf(session.key)?.conversation.forgotLine(name, harnessName(session.agent), Date.now());
}

/** Reads which names the sessions on a machine hold: this one for a
    local path, another for `chord://<machine>/`. A session of that machine
    it does not name holds none, as after its core started again. */
export async function readSecretNames(cwd: string): Promise<void> {
  let names: Record<string, string[]>;
  try {
    names = await core().secretNames(cwd);
  } catch {
    return;
  }
  const host = hostOf(cwd);
  for (const token of Object.keys(secrets.held)) {
    if (token in names) continue;
    const row = byToken(token);
    if (row !== null && hostOf(row.project) === host) delete secrets.held[token];
  }
  for (const [session, held] of Object.entries(names)) changed({ session, names: held });
}

/** A machine is back: what its sessions hold is read again. */
export function machineBack(host: string) {
  void readSecretNames(`${host}/`);
}

/** Listens for as long as the window is open, and reads what this
    machine holds. */
export async function followSecrets(): Promise<() => void> {
  const offs = await Promise.all([
    core().onSecretRequest(requested),
    core().onSecretCancel((request) => cancelled(request.id)),
    core().onSecretsChanged(changed),
  ]);
  await readSecretNames("/");
  return () => {
    for (const off of offs) off();
  };
}

/** Test seam. */
export function resetSecrets() {
  secrets.held = {};
  secrets.asks = [];
}
