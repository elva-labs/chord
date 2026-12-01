/**
 * The menu a right-click on an image file in the viewer opens: the image
 * saved as a file in a place the user picks, the image put on the
 * clipboard, the file's path copied, and the file shown in the platform's
 * file manager. A file on another machine can be copied and its path
 * copied, but not saved or shown here.
 */

import { core } from "$lib/core";
import { say } from "$lib/flash.svelte";
import { isRemote } from "$lib/remote.svelte";

export const imageMenu = $state({
  /** The image the menu is for and where it opened, or null when closed.
      `url` is the picture as it is drawn; `path` the file it is of. */
  open: null as { path: string; url: string; x: number; y: number } | null,
});

export function openImageMenu(path: string, url: string, x: number, y: number) {
  imageMenu.open = { path, url, x, y };
}

export function closeImageMenu() {
  imageMenu.open = null;
}

/** The last piece of a path written with either separator. */
function lastOf(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** The name of the folder a path is in. */
export function folderNameOf(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.length >= 2 ? parts[parts.length - 2] : "the root";
}

function reason(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  return text.replace(/^Error:\s*/, "");
}

/** Whether the file can be saved to, and shown in, this machine's own
    places. */
export function onThisMachine(path: string): boolean {
  return !isRemote(path);
}

/** Save image as: the native dialog in Downloads with the file's name,
    then the file copied there. Cancelling does nothing. */
export async function saveImage(path: string) {
  closeImageMenu();
  try {
    const chosen = await core().pickSavePath(lastOf(path));
    if (chosen === null) return;
    await core().copyFile(path, chosen);
    say(`Saved ${lastOf(chosen)} to ${folderNameOf(chosen)}`);
  } catch (error) {
    say(`Could not save the image: ${reason(error)}`);
  }
}

/** The pixels of a picture as the image decodes them. */
async function pixels(url: string): Promise<{ rgba: Uint8Array; width: number; height: number }> {
  const picture = new Image();
  picture.src = url;
  await picture.decode();
  const width = picture.naturalWidth || picture.width;
  const height = picture.naturalHeight || picture.height;
  if (!width || !height) throw new Error("the image has no size");
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext("2d");
  if (context === null) throw new Error("no canvas to draw it on");
  context.drawImage(picture, 0, 0, width, height);
  const data = context.getImageData(0, 0, width, height).data;
  return { rgba: new Uint8Array(data.buffer, data.byteOffset, data.byteLength), width, height };
}

/** Copy image: the picture itself on the clipboard. */
export async function copyImage(url: string) {
  closeImageMenu();
  try {
    const { rgba, width, height } = await pixels(url);
    await core().copyImage(rgba, width, height);
    say("Copied the image");
  } catch (error) {
    say(`Could not copy the image: ${reason(error)}`);
  }
}

export async function copyImagePath(path: string) {
  closeImageMenu();
  try {
    await core().copyText(path);
    say(`Copied ${path}`);
  } catch (error) {
    say(`Could not copy the path: ${reason(error)}`);
  }
}

export async function revealImage(path: string) {
  closeImageMenu();
  if (isRemote(path)) return;
  try {
    await core().revealPath(path);
  } catch (error) {
    say(`Could not show it: ${reason(error)}`);
  }
}

/** Test seam. */
export function resetImageMenu() {
  imageMenu.open = null;
}
