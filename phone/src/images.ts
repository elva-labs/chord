import type { IntegratedImage } from "./core";

/**
 * Images picked from the phone, made ready to send: a photo straight from
 * the camera is many times larger than an agent reads, so one longer than
 * `LONGEST` on a side is drawn down to it before it leaves the phone.
 */

/** The longest side an image is sent at, in pixels: the most an agent
    reads of one without scaling it down itself. */
export const LONGEST = 1568;

/** The kinds of image an agent takes as they are. */
export const SENT_AS_IS = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** The width and height an image of `width` by `height` is sent at. */
export function scaledSize(width: number, height: number): { width: number; height: number } {
  const scale = Math.min(1, LONGEST / Math.max(width, height, 1));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

function base64Of(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ""));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

/** The image `file` holds, as it is sent: as it is where it is small
    enough and of a kind the agent takes, else drawn down, a PNG as a PNG
    and anything else as a JPEG. Null for a file that is no image. */
export async function readyImage(file: Blob): Promise<IntegratedImage | null> {
  if (!file.type.startsWith("image/")) return null;
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    return null;
  }
  const size = scaledSize(bitmap.width, bitmap.height);
  if (size.width === bitmap.width && size.height === bitmap.height && SENT_AS_IS.includes(file.type)) {
    bitmap.close();
    return { mediaType: file.type, data: await base64Of(file) };
  }
  const canvas = document.createElement("canvas");
  canvas.width = size.width;
  canvas.height = size.height;
  const drawing = canvas.getContext("2d");
  if (drawing === null) {
    bitmap.close();
    return null;
  }
  drawing.drawImage(bitmap, 0, 0, size.width, size.height);
  bitmap.close();
  const mediaType = file.type === "image/png" ? "image/png" : "image/jpeg";
  const drawn = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, mediaType, 0.85));
  if (drawn === null) return null;
  return { mediaType, data: await base64Of(drawn) };
}
