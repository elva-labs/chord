import type { IntegratedImage } from "./core";
import { apart, MissingHistoryImage } from "$lib/historyImages";
import type { Phone } from "./phone";

export const openPicture = Symbol("openPicture");
export type OpenPicture = (image: IntegratedImage, thumbnail: string) => void;

/** What the computer answers for a picture over its limits or that it
    cannot decode. Asking again ends the same way. */
export const UNSHOWABLE = "This image can't be shown.";

type Part = { data: string; mediaType: string; total: number };
const CHUNK = 32 * 1024;
const MAX = 4 * 1024 * 1024;

/** A single outstanding part across the page. A scrolled-away picture
    releases its place without starting any more calls. */
let tail = Promise.resolve();
function next(read: () => Promise<Part | null>) {
  const part = tail.then(read);
  tail = part.then(() => {}, () => {});
  return part;
}

/** The account is captured by the caller before any asynchronous work. */
export async function pictureOf(phone: Phone, image: IntegratedImage, full: boolean, online: boolean, signal: AbortSignal) {
  if (!apart(image) || !image.picture) return null;
  const { project: machine, session: token } = image.from;
  const { id } = image.picture;
  const scope = /^chord:([a-f0-9]{64}):/.exec(image.ref)?.[1];
  const cached = await phone.pictureCache?.(machine, token, id, full).catch(() => null);
  if (cached) return cached;
  if (!online) return null;
  let data = "";
  let total: number | undefined;
  let mediaType: string | undefined;
  do {
    const part = await next(async () => {
      signal.throwIfAborted();
      return phone.conversationCall<Part | null>(machine, token, "history_images", { picture: id, full, offset: data.length, ...(scope && { scope }) });
    });
    signal.throwIfAborted();
    if (!part) throw new MissingHistoryImage();
    total ??= part.total;
    mediaType ??= part.mediaType;
    if (!Number.isInteger(total) || total > (full ? MAX : CHUNK) || part.total !== total ||
        !/^image\/(png|jpeg|gif|webp)$/.test(mediaType) || part.mediaType !== mediaType ||
        !part.data || part.data.length !== Math.min(CHUNK, total - data.length)) {
      throw new Error("Invalid picture part.");
    }
    data += part.data;
  } while (data.length < total);
  const loaded = { mediaType, data };
  void phone.pictureCache?.(machine, token, id, full, loaded).catch(() => {});
  return loaded;
}
