/** Calls `done` once the pictures are decoded and a frame with them has been
    drawn. One that cannot be read holds up nothing. */
export function painted(images: HTMLImageElement[], done: () => void) {
  let active = true;
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  void (async () => {
    await Promise.allSettled(images.map(image => image.decode()));
    await frame();
    await frame();
    if (active) done();
  })();
  return () => { active = false; };
}
