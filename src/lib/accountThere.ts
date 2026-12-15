import { core, type HarnessId } from "$lib/core";
import { OWN_LABEL, accountOf, accounts, dirFor } from "$lib/accounts.svelte";
import { harnessLabel } from "$lib/harness.svelte";
import { hostOf, machineName } from "$lib/remote.svelte";

/**
 * The account a new session on another machine starts under.
 *
 * The accounts are kept with the settings of the machine the window runs
 * on, and a session elsewhere is given the directories they name, read on
 * that machine. An account is on that machine for a harness when its
 * directory for the harness is there, or when it names none for it. One
 * that is not would start the harness with no login and no record of the
 * folders it trusts.
 *
 * A start that names no account of its own, and would run under one the
 * machine lacks, runs under the project's account where the machine has
 * it, else under Default. A start that names the account is refused, with
 * a line naming the account and the ones the machine has. Where the machine
 * cannot be asked, as one running an older Chord, the start goes on under
 * the account it was given.
 */

/** The account to start under, null for Default, or why the start is
    refused. */
export type There = { account: string | null } | { refusal: string };

/** Where a start that names an account the machine lacks is refused. */
export function missingLine(account: string, machine: string, agent: HarnessId, here: string[]): string {
  const dir = dirFor(account, agent);
  const own = `${OWN_LABEL} for the harnesses' own login`;
  const others = here.filter((name) => name !== account);
  return (
    `There is no account called ${account} on ${machine} for ${harnessLabel(agent)}: ${dir ?? "its directory"} is not there. ` +
    (others.length === 0
      ? `The only account there is ${own}.`
      : `The accounts there are ${others.join(", ")}, and ${own}.`)
  );
}

/** Whether the machine `project` is on is asked about the account: a
    project elsewhere, under an account that names a directory for the
    harness. */
export function asksThere(project: string, agent: HarnessId, account: string | null): boolean {
  return hostOf(project) !== null && account !== null && dirFor(account, agent) !== undefined;
}

/** The account a new session of `agent` in `project` starts under, where
    `account` is the one it would start under and `named` says whether the
    start named it. A project on this machine keeps it as it is. */
export async function accountThere(
  project: string,
  agent: HarnessId,
  account: string | null,
  named: boolean,
): Promise<There> {
  const host = hostOf(project);
  if (host === null || !asksThere(project, agent, account) || account === null) return { account };
  let here: string[];
  try {
    const answer: unknown = await core().accountsHere(agent, project, { ...accounts.list });
    if (!Array.isArray(answer)) return { account };
    here = answer.filter((name): name is string => typeof name === "string" && name in accounts.list);
  } catch {
    return { account };
  }
  if (here.includes(account)) return { account };
  if (named) return { refusal: missingLine(account, machineName(host), agent, here) };
  const own = accountOf(project);
  return { account: own !== null && here.includes(own) ? own : null };
}
