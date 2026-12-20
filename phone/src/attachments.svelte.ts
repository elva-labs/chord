import type { IntegratedImage } from "./core";
import { readyImage } from "./images";

/** A draft's image reads and their results, kept through composer remounts.
    Clearing the draft's account discards even reads that finish later. */
export class Attachments {
  images = $state<IntegratedImage[]>([]);
  reading = $state(0);
  failed = $state(false);
  #generation = 0;
  awaitingPicker = false;

  opened() { this.awaitingPicker = true; }
  returnedWithoutResult(reason = "picker-no-result-on-return") {
    if (!this.awaitingPicker) return;
    this.awaitingPicker = false;
    this.failed = true;
    console.warn(`chord-phone: ${reason}`);
  }

  async pick(files: readonly Blob[]) {
    this.awaitingPicker = false;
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
    this.awaitingPicker = false;
    this.images = [];
    this.reading = 0;
    this.failed = false;
  }
}
