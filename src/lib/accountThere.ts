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
 * it, else under Default, and says so in a line. A start that names the
 * account is refused, with a line saying its folder is not on the machine
 * and naming the accounts the machine has. Where the machine cannot be
 * asked, as one running an older Chord, the start goes on under the
 * account it was given.
 */

/** The account to start under, null for Default, with the line saying why
    where it is not the one given; or why the start is refused. */
export type There = { account: string | null; instead?: string } | { refusal: string };

/** The account's folder for the harness is not on the machine. */
function notThere(account: string, machine: string, agent: HarnessId): string {
  const dir = dirFor(account, agent);
  return `The account ${account} has no folder for ${harnessLabel(agent)} on ${machine}: ${dir ?? "its folder"} is not there.`;
}

/** Why a start that names an account whose folder is not on the machine
    is refused, with the accounts the machine has. */
export function missingLine(account: string, machine: string, agent: HarnessId, here: string[]): string {
  const own = `${OWN_LABEL} for ${harnessLabel(agent)}'s own login`;
  const others = here.filter((name) => name !== account);
  return (
    `${notThere(account, machine, agent)} ` +
    (others.length === 0
      ? `The only account there is ${own}.`
      : `The accounts there are ${others.join(", ")}, and ${own}.`)
  );
}

/** What a start that gave way to another account says of it. */
export function insteadLine(account: string, used: string | null, project: string, machine: string, agent: HarnessId): string {
  const under =
    used === null ? OWN_LABEL : used === accountOf(project) ? `the project's account, ${used}` : used;
  return `Started under ${under}. ${notThere(account, machine, agent)}`;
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
  const machine = machineName(host);
  if (named) return { refusal: missingLine(account, machine, agent, here) };
  const own = accountOf(project);
  const used = own !== null && here.includes(own) ? own : null;
  return { account: used, instead: insteadLine(account, used, project, machine, agent) };
}
