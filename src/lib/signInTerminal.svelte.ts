import { dirFor } from "$lib/accounts.svelte";
import { harnessProfile } from "$lib/harness.svelte";
import { linkOf, startAgain } from "$lib/integrated.svelte";
import { focusPane, terminalVisible, toggleTerminal } from "$lib/layout.svelte";
import { hostOf } from "$lib/remote.svelte";
import { byKey, type Session } from "$lib/sessions.svelte";
import { byKey as shellByKey, close, runIn, select } from "$lib/terminals.svelte";

/** The shell each session's sign-in was last opened in, by session key. */
const opened = new Map<string, string>();

/** An account's directory as a shell takes it whole: one with more than
    plain characters in single quotes, after the `~/` the shell expands. */
function quoted(dir: string): string {
  if (/^[\w@%+=:,./~-]+$/.test(dir)) return dir;
  const home = dir.startsWith("~/") ? "~/" : "";
  return `${home}'${dir.slice(home.length).replaceAll("'", "'\\''")}'`;
}

/** The command that signs the session's account in from a terminal: the
    agent's own, with the variable that names the account's directory where
    the account has one. */
export function signInCommandOf(session: Pick<Session, "account" | "agent">): string {
  const profile = harnessProfile(session.agent);
  const dir = dirFor(session.account, session.agent);
  return dir === undefined ? profile.signIn : `${profile.configVar}=${quoted(dir)} ${profile.signIn}`;
}

/**
 * Opens a terminal of the session's that runs its agent's own sign-in
 * command, for an agent that signs in only from its own prompt and for a
 * session on another machine, whose shell runs there and for the account
 * the session is under. Once its shell ends, however it does, or the user
 * closes it, the session starts again by itself, unless it has got past
 * the sign-in some other way meanwhile. Asked again while the shell is
 * live, it brings it to the front. One that ended badly or never came up
 * stays listed with why, until it is asked again and a new one takes its
 * place.
 */
export function openSignInTerminal(key: string) {
  const session = byKey(key);
  if (session === null) return;
  const last = shellByKey(opened.get(key) ?? "");
  const live = last !== null && last.status !== "crashed" && last.status !== "failed";
  if (live) select(last.key);
  else {
    const command = hostOf(session.project) === null ? harnessProfile(session.agent).signIn : signInCommandOf(session);
    const shell = runIn({ project: session.project, session: key }, command, () => {
      if (opened.get(key) !== shell.key) return;
      if (linkOf(key)?.conversation.notLoggedIn === true) void startAgain(key);
    });
    opened.set(key, shell.key);
    if (last !== null) close(last.key);
  }
  if (!terminalVisible()) toggleTerminal();
  else focusPane("terminal");
}
