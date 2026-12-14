import { emojisOf, type Emoji } from "$lib/emoji";

/**
 * The emojis the message box completes by name. The list is a file of its
 * own that is read the first time a colon starts a name, so it is not in
 * the way the window starts.
 */
let loaded = $state<Emoji[] | null>(null);
let reading: Promise<void> | null = null;

export const emojis = {
  /** The list, or null until it has been read. */
  get list(): Emoji[] | null {
    return loaded;
  },
};

/** Reads the list, once. */
export function loadEmojis(): Promise<void> {
  reading ??= import("$lib/emojis/emojis.json")
    .then((file) => {
      loaded = emojisOf(file.default as [string, string, string][]);
    })
    .catch(() => {
      reading = null;
    });
  return reading;
}
