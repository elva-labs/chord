/**
 * The harness files in `~/.chord/harnesses`, as the Setup tab lists them.
 * A switch turned is saved by the core and the list read again, so each row
 * says what the core now holds.
 */
import { core, type ManifestHarness } from "$lib/core";
import { sentence } from "$lib/manifestRows";

export const manifests = $state({
  /** The last list read, or null before the first one. */
  list: null as ManifestHarness[] | null,
  /** The file whose switch is being saved. */
  turning: null as string | null,
  /** Why the last read or switch failed, as a sentence. */
  error: null as string | null,
});

/** A failure's reason as a sentence. */
function reason(error: unknown): string {
  return sentence(error instanceof Error ? error.message : String(error));
}

/** Reads the folder again. */
export async function readManifests(): Promise<void> {
  try {
    manifests.list = await core().manifestHarnesses();
    manifests.error = null;
  } catch (error) {
    manifests.error = reason(error);
  }
}

/** Turns the harness in `file` on or off for the next start, approving
    the file as it was listed, by its `hash`. One that cannot be saved says
    why, and the list is read again, so a file that changed shows what it
    holds now. */
export async function turnManifest(file: string, on: boolean, hash: string | null): Promise<void> {
  manifests.turning = file;
  try {
    await core().manifestHarnessSet(file, on, hash);
    await readManifests();
  } catch (error) {
    await readManifests();
    manifests.error = reason(error);
  } finally {
    manifests.turning = null;
  }
}

/** Shows the folder in the file manager, made first where it is missing. */
export async function showManifestFolder(): Promise<void> {
  try {
    await core().revealPath(await core().manifestFolder());
  } catch (error) {
    manifests.error = reason(error);
  }
}
