import { core, type IntegratedTrustOptions, type IntegratedTrustStatus } from "$lib/core";

/** Only hosts without the status method can ask about the working folder
    without first naming the target. */
export async function trustStatus(options: IntegratedTrustOptions) {
  try {
    return await core().integratedTrustStatus(options);
  } catch (error) {
    const why = String(error).replace(/^Error:\s*/, "");
    if (why.startsWith("no such method")) return undefined;
    throw error;
  }
}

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
