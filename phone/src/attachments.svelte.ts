import type { IntegratedImage } from "./core";
import { readyImage } from "./images";

/** A draft's image reads and their results, kept through composer remounts.
    Clearing the draft's account discards even reads that finish later. */
export class Attachments {
  images = $state<IntegratedImage[]>([]);
  reading = $state(0);
  failed = $state(false);
  #generation = 0;

  async pick(files: readonly Blob[]) {
    if (files.length === 0) return;
    const generation = this.#generation;
    this.failed = false;
    this.reading += files.length;
    for (const file of files) {
      if (generation !== this.#generation) return;
      try {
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
    this.images = [];
    this.reading = 0;
    this.failed = false;
  }
}
