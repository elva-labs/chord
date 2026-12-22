import type { IntegratedImage } from "./core";
import { readyImage } from "./images";

/** A draft's picker, reads and images, kept through composer remounts.
    Clearing the draft's account discards even reads that finish later. */
export class Attachments {
  images = $state<IntegratedImage[]>([]);
  reading = $state(0);
  failed = $state(false);
  #generation = 0;
  #closePicker = $state<(() => void) | null>(null);

  get awaitingPicker() { return this.#closePicker !== null; }

  /** Each chooser owns its input until Android answers or the writer
      abandons it. Neither navigation nor a lock changes its destination. */
  openPicker() {
    this.#closePicker?.();
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/*";
    input.multiple = true;
    input.hidden = true;
    input.dataset.testid = "attach-input";
    document.body.append(input);

    const listeners = new AbortController();
    const { signal } = listeners;
    const previousFailure = this.failed;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const watch = (event?: Event) => {
      clearTimeout(timer);
      if (event?.type === "blur" || document.visibilityState === "hidden" || this.failed) return;
      timer = setTimeout(() => {
        this.failed = true;
        console.warn("chord-phone: picker-no-result-on-return");
      }, 1000);
    };
    const close = () => {
      clearTimeout(timer);
      listeners.abort();
      input.remove();
      this.#closePicker = null;
    };
    this.#closePicker = close;
    input.addEventListener("cancel", () => {
      close();
      this.failed = previousFailure;
    }, { signal });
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
    // A chooser that never opens may leave the page visible throughout.
    watch();
    input.click();
  }

  continueWithout() {
    this.#closePicker?.();
    this.failed = false;
  }

  async pick(files: readonly Blob[]) {
    if (files.length === 0) { this.failed = true; return; }
    const generation = this.#generation;
    this.failed = false;
    this.reading += files.length;
    for (const file of files) {
      if (generation !== this.#generation) return;
      try {
        if (file.size === 0) { this.failed = true; continue; }
        const image = await readyImage(file);
        if (generation !== this.#generation) return;
        if (image === null) this.failed = true;
        else this.images = [...this.images, image];
      } catch {
        if (generation === this.#generation) this.failed = true;
      } finally {
        if (generation === this.#generation) this.reading -= 1;
      }
    }
  }

  clear() {
    this.#generation += 1;
    this.#closePicker?.();
    this.images = [];
    this.reading = 0;
    this.failed = false;
  }
}
