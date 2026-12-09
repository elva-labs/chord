/**
 * The harness files in `~/.chord/harnesses`, as the Setup tab lists them.
 * A switch turned is saved by the core and the list read again, so each row
 * says what the core now holds.
 */
import { core, type ManifestHarness } from "$lib/core";

export const manifests = $state({
  /** The last list read, or null before the first one. */
  list: null as ManifestHarness[] | null,
  /** The file whose switch is being saved. */
  turning: null as string | null,
  error: null as string | null,
});

/** Reads the folder again. */
export async function readManifests(): Promise<void> {
  try {
    manifests.list = await core().manifestHarnesses();
    manifests.error = null;
  } catch (error) {
    manifests.error = String(error);
  }
}

/** Turns the harness in `file` on or off for the next start. */
export async function turnManifest(file: string, on: boolean): Promise<void> {
  manifests.turning = file;
  try {
    await core().manifestHarnessSet(file, on);
    await readManifests();
  } catch (error) {
    manifests.error = String(error);
  } finally {
    manifests.turning = null;
  }
}

/** Shows the folder in the file manager, made first where it is missing. */
export async function showManifestFolder(): Promise<void> {
  try {
    await core().revealPath(await core().manifestFolder());
  } catch (error) {
    manifests.error = String(error);
  }
}
