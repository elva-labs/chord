import type { IntegratedTrustStatus } from "$lib/core";

/** The host names the record separately from the session's resolved path.
    Hosts predating worktree scope may still supply a target. */
export function trustPlace(session: string, status?: IntegratedTrustStatus) {
  const resolved = status?.resolved ?? session;
  const target = status?.target;
  const repository = status?.worktree === undefined
    ? target !== undefined && target !== session && target !== resolved
    : status.worktree !== null;
  return {
    session, resolved, target, repository,
    inside: status?.worktree?.inside ?? false,
    scope: status?.worktree?.scope ?? "covers the whole repository and all its worktrees, including later ones.",
    folder: target === resolved ? session : target ?? session,
  };
}

export type TrustPlace = ReturnType<typeof trustPlace>;
