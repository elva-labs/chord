/**
 * The harness files in `~/.chord/harnesses`, as the Setup tab lists them.
 * A switch turned, or a file removed, is saved by the core and the list read
 * again, so each row says what the core now holds.
 */
import { core, type ManifestHarness } from "$lib/core";
import { sentence } from "$lib/manifestRows";
import { refreshHarnesses } from "$lib/harness.svelte";
import { checkSetup } from "$lib/setup.svelte";

export const manifests = $state({
  /** The last list read, or null before the first one. */
  list: null as ManifestHarness[] | null,
  /** The file whose switch is being saved. */
  turning: null as string | null,
  /** The file whose Remove asks to be confirmed. */
  asking: null as string | null,
  /** The file being removed. */
  removing: null as string | null,
  /** Why the last read or switch failed, as a sentence. */
  error: null as string | null,
});

/** A failure's reason as a sentence. */
function reason(error: unknown): string {
  return sentence(error instanceof Error ? error.message : String(error));
}

let readGeneration = 0;

/** Reads the folder again. */
export async function readManifests(): Promise<void> {
  const generation = ++readGeneration;
  try {
    const listed = await core().manifestHarnesses();
    if (generation !== readGeneration) return;
    manifests.list = listed;
    if (manifests.list.length === 0) {
      await refreshHarnesses();
    } else if (manifests.list.some((row) => row.pending != null)) {
      await refreshHarnesses();
      await checkSetup();
    }
    manifests.error = null;
  } catch (error) {
    if (generation === readGeneration) manifests.error = reason(error);
  }
}

/** Reads the machine afresh, then the folder: the list searches the PATH
    the fresh read takes from the login shell, so a program installed
    meanwhile is found for a file too. */
export async function checkAgain(): Promise<void> {
  await checkSetup(true);
  await readManifests();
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

/** Removes the harness file `file` from this machine, as it was listed,
    by its `hash`. One that cannot be removed says why, and the list is
    read again either way, so a removed file's row goes and a changed one
    shows what it holds now. */
export async function removeManifest(file: string, hash: string): Promise<void> {
  manifests.removing = file;
  try {
    await core().manifestHarnessRemove(file, hash);
    await readManifests();
  } catch (error) {
    await readManifests();
    manifests.error = reason(error);
  } finally {
    manifests.removing = null;
    manifests.asking = null;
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
