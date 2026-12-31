import { core, type HarnessId, type MoveFrom } from "$lib/core";
import { harnessLabel } from "$lib/harness.svelte";
import { hostOf, pathOn } from "$lib/remotePath";
import type { Question } from "$lib/moveWords";

/** The grant is bound to the check that produced this question. It is
    never among the warnings a move can accept on a later pass. */
export async function moveTrust(project: string, agent: HarnessId, account: string | null, machine: string, config?: string, moveFrom?: MoveFrom) {
  if (hostOf(project) && config === undefined) return null;
  const options = { project, agent, configDir: config || undefined };
  const status = await core().integratedTrustStatus({ ...options, moveFrom });
  // Missing folders and peers without mapping wait for the held check.
  if (moveFrom && !status.moveFolder) return null;
  if (status.trusted) return null;
  const expected = status.target;
  if (!expected || hostOf(expected) !== hostOf(project) || status.foreign)
    throw new Error(`Check folder trust on ${machine} before moving this session.`);
  const question: Question = {
    title: `Trust ${status.worktree ? "this repository" : "this folder"} on ${machine}?`,
    target: pathOn(expected),
    text: `${harnessLabel(agent)} under ${account || "Default"} needs trust on ${machine}. Settings there can run hooks and MCP servers.` +
      (status.worktree ? ` Trust ${status.worktree.scope}` : ""),
    tip: null, ids: [], way: { kind: "accept", label: "Trust and move" }, missing: null, other: null,
  };
  return { question, grant: () => core().integratedTrust({ ...options, cwd: status.moveFolder ?? undefined, expected }) };
}
