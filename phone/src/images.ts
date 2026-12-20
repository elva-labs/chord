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
    reader.onabort = () => reject(new Error("The image read was interrupted."));
    reader.readAsDataURL(blob);
  });
}

/** Decode through the bitmap API, then the WebView's image element when
    its bitmap decoder cannot open a provider's file. */
async function decode(file: Blob): Promise<{ source: CanvasImageSource; width: number; height: number; close(): void }> {
  try {
    const bitmap = await createImageBitmap(file);
    return { source: bitmap, width: bitmap.width, height: bitmap.height, close: () => bitmap.close() };
  } catch {
    const url = URL.createObjectURL(file);
    const image = new Image();
    try {
      await new Promise<void>((resolve, reject) => {
        image.onload = () => resolve();
        image.onerror = () => reject(new Error("The image could not be decoded."));
        image.src = url;
      });
      return { source: image, width: image.naturalWidth, height: image.naturalHeight, close: () => URL.revokeObjectURL(url) };
    } catch (error) {
      URL.revokeObjectURL(url);
      throw error;
    }
  }
}

/** Recognise the raster formats that can be sent without conversion. */
async function mediaTypeOf(file: Blob): Promise<string> {
  if (file.type !== "" && file.type !== "application/octet-stream") return file.type;
  const bytes = await new Promise<Uint8Array>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
    reader.onerror = () => reject(reader.error);
    reader.onabort = () => reject(new Error("The image read was interrupted."));
    reader.readAsArrayBuffer(file.slice(0, 12));
  });
  const starts = (signature: number[]) => signature.every((byte, at) => bytes[at] === byte);
  if (starts([137,80,78,71,13,10,26,10])) return "image/png";
  if (starts([255,216,255])) return "image/jpeg";
  if (starts([71,73,70,56]) && (bytes[4] === 55 || bytes[4] === 57) && bytes[5] === 97) return "image/gif";
  if (starts([82,73,70,70]) && [87,69,66,80].every((byte, at) => bytes[at + 8] === byte)) return "image/webp";
  return file.type;
}

/** The image `file` holds, as it is sent: as it is where it is small
    enough and of a kind the agent takes, else drawn down, a PNG as a PNG
    and anything else as a JPEG. Null for a file that is no image. */
export async function readyImage(file: Blob): Promise<IntegratedImage | null> {
  if (file.type !== "" && file.type !== "application/octet-stream" && !file.type.startsWith("image/")) return null;
  const kind = await mediaTypeOf(file);
  if (kind !== file.type) file = new Blob([file], { type: kind });
  let bitmap: Awaited<ReturnType<typeof decode>>;
  try {
    bitmap = await decode(file);
  } catch {
    return null;
  }
  try {
    const size = scaledSize(bitmap.width, bitmap.height);
    if (size.width === bitmap.width && size.height === bitmap.height && SENT_AS_IS.includes(file.type)) {
      return { mediaType: file.type, data: await base64Of(file) };
    }
    const canvas = document.createElement("canvas");
    canvas.width = size.width;
    canvas.height = size.height;
    const drawing = canvas.getContext("2d");
    if (drawing === null) return null;
    drawing.drawImage(bitmap.source, 0, 0, size.width, size.height);
    const mediaType = file.type === "image/png" ? "image/png" : "image/jpeg";
    const drawn = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, mediaType, 0.85));
    if (drawn === null) return null;
    return { mediaType, data: await base64Of(drawn) };
  } finally {
    bitmap.close();
  }
}
