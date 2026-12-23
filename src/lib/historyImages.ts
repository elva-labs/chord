import { core, type HistoryOf, type IntegratedEventBody, type IntegratedImage } from "$lib/core";

/**
 * The images of a history read with its images apart, read by their refs
 * when they are wanted: when one is about to be drawn, or goes out again
 * with a message.
 *
 * The images asked for from one history while nothing is read from it go
 * in one read, and those asked for while it is read go in the next, so a
 * conversation's history is read once at a time however many of its
 * images come into view together. Nothing is kept once a read answers: an
 * image's data lives with what asked for it and goes when that does.
 */

/** The transcript no longer contains the requested image. */
export class MissingHistoryImage extends Error {}

/** Whether an image came apart from its history and has no data yet. */
export function apart(image: IntegratedImage): image is IntegratedImage & { ref: string; from: HistoryOf } {
  return image.data === "" && image.ref !== undefined && image.from !== undefined;
}

/** An item of the history `of`, with each image it carries apart told
    where it is read from. */
export function withImagesOf<T extends { event: IntegratedEventBody }>(item: T, of: HistoryOf): T {
  const event = item.event;
  if (event.type !== "message" || !event.images.some((image) => image.ref !== undefined)) return item;
  const images = event.images.map((image) => (image.ref !== undefined && image.data === "" ? { ...image, from: of } : image));
  return { ...item, event: { ...event, images } };
}

interface Asked {
  ref: string;
  resolve: (image: IntegratedImage) => void;
  reject: (error: unknown) => void;
}

/** The asks waiting on each history, by the history; a history is here
    only while a read of it runs or one is asked for. */
const waiting = new Map<string, { of: HistoryOf; asked: Asked[]; reading: boolean }>();

/** How many histories have asks waiting or a read running. Test seam. */
export function readsWaiting(): number {
  return waiting.size;
}

/** An image with its data: as it is, or read by its ref. Fails saying
    why where its history cannot be read or no longer holds it. */
export function whole(image: IntegratedImage): Promise<IntegratedImage> {
  if (!apart(image)) return Promise.resolve(image);
  const key = JSON.stringify([image.from.agent, image.from.project, image.from.cwd ?? null, image.from.session, image.from.configDir ?? null]);
  const { from, ref } = image;
  return new Promise<IntegratedImage>((resolve, reject) => {
    let queue = waiting.get(key);
    if (queue === undefined) {
      queue = { of: from, asked: [], reading: false };
      waiting.set(key, queue);
    }
    queue.asked.push({ ref, resolve, reject });
    if (!queue.reading) {
      queue.reading = true;
      queueMicrotask(() => void read(key));
    }
  });
}

/** The images given, each with its data. */
export function allWhole(images: readonly IntegratedImage[]): Promise<IntegratedImage[]> {
  return Promise.all(images.map(whole));
}

async function read(key: string) {
  const queue = waiting.get(key);
  if (queue === undefined) return;
  const asked = queue.asked.splice(0);
  try {
    const refs = [...new Set(asked.map((one) => one.ref))];
    const found = await core().historyImages(queue.of, refs);
    for (const one of asked) {
      const image = found[refs.indexOf(one.ref)] ?? null;
      if (image === null || image.data === "") one.reject(new MissingHistoryImage("the conversation no longer holds this image"));
      else one.resolve({ mediaType: image.mediaType, data: image.data });
    }
  } catch (error) {
    for (const one of asked) one.reject(error);
  }
  if (queue.asked.length > 0) void read(key);
  else waiting.delete(key);
}

/** A view can explain why an image's source is away and retry reads that
    can return. The desktop has no such policy. */
export const HISTORY_IMAGE_POLICY = Symbol("history-image-policy");
export interface HistoryImagePolicy {
  tile?: import("svelte").Component<{ image: IntegratedImage; name: string }>;
  unavailable(image: IntegratedImage): string | null;
}
