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
  #picker = $state.raw<{ close(): void; takeFiles(): boolean } | null>(null);

  get awaitingPicker() { return this.#picker !== null; }
  get warning() {
    if (this.problem) return this.problem;
    if (this.released) return MADE_ROOM;
    if (this.#timedOut) return "Could not attach an image. The picker hasn’t returned a result.";
    return "Could not attach an image. The attachment was interrupted.";
  }
  get needsChoice() { return this.failed || this.#timedOut; }

  /** An interrupted pick needs a decision even when earlier images survived. */
  get needsReattachment() {
    return this.reading > 0 || this.awaitingPicker || this.needsChoice;
  }

  /** Each chooser owns its input until Android answers or the writer
      abandons it. Neither navigation nor a lock changes its destination. */
  openPicker() {
    if (this.#picker) {
      if (this.#picker.takeFiles()) return;
      // Cancelling a retry still leaves the first pick unresolved.
      this.#picker.close();
      this.failed = true;
    }
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/*";
    input.multiple = true;
    input.hidden = true;
    input.dataset.testid = "attach-input";
    document.body.append(input);

    // Older Android WebViews ignore the signal option on event listeners.
    const removals: (() => void)[] = [];
    function listen(target: EventTarget, type: string, handler: EventListener) {
      target.addEventListener(type, handler);
      removals.push(() => target.removeEventListener(type, handler));
    }
    let timer: ReturnType<typeof setTimeout> | undefined;
    const watch = (event: Event) => {
      if (event.type === "blur" || document.visibilityState === "hidden") {
        clearTimeout(timer);
        timer = undefined;
        return;
      }
      if (timer !== undefined) return;
      timer = setTimeout(() => {
        timer = undefined;
        if (takeFiles() || this.needsChoice) return;
        this.#timedOut = true;
        console.warn("chord-phone: picker-no-result-on-return");
      }, 1000);
    };
    const close = () => {
      clearTimeout(timer);
      for (const remove of removals) remove();
      input.remove();
      this.#picker = null;
      this.#timedOut = false;
    };
    const takeFiles = () => {
      const files = Array.from(input.files ?? []);
      if (!files.length) return false;
      close();
      if (files.some(file => file.size === 0)) console.warn("chord-phone: picker-zero-byte-file");
      void this.pick(files);
      return true;
    };
    this.#picker = { close, takeFiles };
    listen(input, "input", takeFiles);
    listen(input, "cancel", () => {
      if (!takeFiles()) close();
    });
    listen(input, "change", () => {
      if (takeFiles()) return;
      close();
      console.warn("chord-phone: picker-empty-result");
      void this.pick([]);
    });
    listen(window, "focus", watch);
    listen(window, "blur", watch);
    listen(document, "visibilitychange", watch);
    // A tap or keystroke also confirms a return on WebViews that keep
    // the page visible and focused throughout the pick.
    listen(window, "pointerdown", watch);
    listen(window, "keydown", watch);
    try {
      input.click();
    } catch {
      close();
      this.failed = true;
      this.problem = "Could not open the photo picker.";
    }
  }

  continueWithout() {
    this.#picker?.close();
    this.released = false;
    this.problem = null;
    this.failed = false;
  }

  async pick(files: readonly Blob[]) {
    if (files.length === 0) {
      this.failed = true;
      this.problem = "Could not attach an image. The picker returned no files.";
      return;
    }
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
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        const image = file.size === 0 ? null : await Promise.race([
          readyImage(file),
          new Promise<undefined>(resolve => { timer = setTimeout(() => resolve(undefined), 30_000); }),
        ]);
        if (generation !== this.#generation) return;
        if (image === undefined) reject("Preparing the image took too long.");
        else if (file.size === 0) reject("The file is empty.");
        else if (!image?.data) reject("The image could not be read or resized.");
        else if (!this.fits(image)) reject("It would exceed the phone’s limit for saved images.");
        else {
          this.images = [...this.images, image];
          this.addedAt = Date.now();
        }
      } catch {
        if (generation === this.#generation) reject("The image could not be read.");
      } finally {
        clearTimeout(timer);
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
    this.#picker?.close();
    this.images = [];
    this.reading = 0;
    this.problem = null;
    this.failed = false;
  }
}
