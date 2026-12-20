import { readyImage } from "../../src/images";

afterEach(() => vi.unstubAllGlobals());

test("a provider file without a MIME type is decoded and encoded as an image", async () => {
  const close = vi.fn();
  vi.stubGlobal("createImageBitmap", vi.fn(async () => ({ width: 1, height: 1, close })));
  const drawImage = vi.fn();
  const context = vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ drawImage } as unknown as CanvasRenderingContext2D);
  const blob = vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((done) => done(new Blob(["photo"], { type: "image/jpeg" })));
  try {
    await expect(readyImage(new Blob(["photo"]))).resolves.toEqual({ mediaType: "image/jpeg", data: "cGhvdG8=" });
    expect(drawImage).toHaveBeenCalledOnce();
    expect(close).toHaveBeenCalledOnce();
  } finally { context.mockRestore(); blob.mockRestore(); }
});

test("an untyped PNG keeps its bytes and transparency", async () => {
  vi.stubGlobal("createImageBitmap", vi.fn(async () => ({ width: 1, height: 1, close() {} })));
  const bytes = Uint8Array.from([137,80,78,71,13,10,26,10,0]);
  const result = await readyImage(new Blob([bytes]));
  expect(result).toEqual({ mediaType: "image/png", data: btoa(String.fromCharCode(...bytes)) });
});
