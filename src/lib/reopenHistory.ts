import { loadHistories } from "$lib/sessions.svelte";
import { refreshSessionStore } from "$lib/sessionStore";
import { hostOf } from "$lib/remotePath";

/** Recovers ancestry before stale open rows can start any conversations. */
export async function prepareReopen(projects: string[]): Promise<void> {
  const unique = [...new Set(projects)];
  if (unique.length === 0) return;
  await loadHistories(unique);
  const targets = new Map(unique.map((project) => [hostOf(project), project]));
  await Promise.all([...targets.values()].map(refreshSessionStore));
}
