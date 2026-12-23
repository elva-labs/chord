import type { IntegratedImage } from "./core";
import { readyImage } from "./images";

/** Why a message or a draft lost its images to newer ones. */
export const MADE_ROOM = "The image was removed from this phone to make room for newer ones.";

/** A draft's picker, reads and images, kept through composer remounts.
    Clearing the draft's account discards even reads that finish later. */
export class Attachments {
  constructor(private readonly fits: (image: IntegratedImage) => boolean = () => true) {}

  problem = $state<string | null>(null);
  images = $state<IntegratedImage[]>([]);
  /** When an image was last added, in milliseconds; 0 where not known. */
  addedAt = 0;
  /** The draft's images went to make room for newer ones. */
  released = $state(false);
  reading = $state(0);
  failed = $state(false);
  #timedOut = $state(false);
  #generation = 0;
  #closePicker = $state<(() => void) | null>(null);

  get awaitingPicker() { return this.#closePicker !== null; }
  get needsChoice() { return this.failed || this.#timedOut; }

  /** An interrupted pick needs a decision even when earlier images survived. */
  get needsReattachment() {
    return this.reading > 0 || this.awaitingPicker || this.needsChoice;
  }

  /** Each chooser owns its input until Android answers or the writer
      abandons it. Neither navigation nor a lock changes its destination. */
  openPicker() {
    if (this.#closePicker) {
      // Cancelling a retry still leaves the first pick unresolved.
      this.#closePicker();
      this.failed = true;
    }
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/*";
    input.multiple = true;
    input.hidden = true;
    input.dataset.testid = "attach-input";
    document.body.append(input);

    const listeners = new AbortController();
    const { signal } = listeners;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const watch = (event: Event) => {
      if (event.type === "blur" || document.visibilityState === "hidden") {
        clearTimeout(timer);
        timer = undefined;
        return;
      }
      if (timer !== undefined || this.needsChoice) return;
      timer = setTimeout(() => {
        this.#timedOut = true;
        console.warn("chord-phone: picker-no-result-on-return");
      }, 1000);
    };
    const close = () => {
      clearTimeout(timer);
      listeners.abort();
      input.remove();
      this.#closePicker = null;
      this.#timedOut = false;
    };
    this.#closePicker = close;
    input.addEventListener("cancel", close, { signal });
    input.addEventListener("change", () => {
      const files = [...(input.files ?? [])];
      close();
      if (files.length === 0) console.warn("chord-phone: picker-empty-result");
      if (files.some(file => file.size === 0)) console.warn("chord-phone: picker-zero-byte-file");
      void this.pick(files);
    }, { signal });
    window.addEventListener("focus", watch, { signal });
    window.addEventListener("blur", watch, { signal });
    document.addEventListener("visibilitychange", watch, { signal });
    // A tap or keystroke also confirms a return on WebViews that keep
    // the page visible and focused throughout the pick.
    window.addEventListener("pointerdown", watch, { signal, once: true });
    window.addEventListener("keydown", watch, { signal, once: true });
    input.click();
  }

  continueWithout() {
    this.#closePicker?.();
    this.released = false;
    this.problem = null;
    this.failed = false;
  }

  async pick(files: readonly Blob[]) {
    if (files.length === 0) { this.failed = true; return; }
    const generation = this.#generation;
    this.released = false;
    this.problem = null;
    this.failed = false;
    this.reading += files.length;
    const problems: string[] = [];
    for (const [index, file] of files.entries()) {
      if (generation !== this.#generation) return;
      const name = file instanceof File && file.name ? file.name : `image ${index + 1}`;
      const reject = (reason: string) => {
        this.failed = true;
        problems.push(`Could not attach ${name}. ${reason}`);
        this.problem = problems.join(" ");
      };
      try {
        const image = file.size === 0 ? null : await readyImage(file);
        if (generation !== this.#generation) return;
        if (image === null) reject("The image could not be read.");
        else if (!this.fits(image)) reject("It would exceed the phone’s limit for saved images.");
        else {
          this.images = [...this.images, image];
          this.addedAt = Date.now();
        }
      } catch {
        if (generation === this.#generation) reject("The image could not be read.");
      } finally {
        if (generation === this.#generation) this.reading -= 1;
      }
    }
  }

  /** Lets the images go for newer ones elsewhere. The writer is asked for
      them again if the session comes back. */
  release() {
    this.images = [];
    this.released = true;
    this.failed = true;
  }

  clear() {
    this.#generation += 1;
    this.released = false;
    this.#closePicker?.();
    this.images = [];
    this.reading = 0;
    this.problem = null;
    this.failed = false;
  }
}
