import { harnessProfile } from "$lib/harness.svelte";
import { startAgain } from "$lib/integrated.svelte";
import { focusPane, terminalVisible, toggleTerminal } from "$lib/layout.svelte";
import { byKey } from "$lib/sessions.svelte";
import { runIn } from "$lib/terminals.svelte";

/** Opens a terminal of the session's that runs its agent's own sign-in
    command, for an agent that signs in only from its own prompt. Once the
    user closes it, the session starts again by itself. */
export function openSignInTerminal(key: string) {
  const session = byKey(key);
  if (session === null) return;
  runIn({ project: session.project, session: key }, harnessProfile(session.agent).signIn, () => void startAgain(key));
  if (!terminalVisible()) toggleTerminal();
  else focusPane("terminal");
}
