// Raster host backed by OffscreenCanvas: works in Web Workers and Electron renderers.
import type { Canvas, Ctx2D, Drawable, Frame, Raster } from '../src/types';

type OC = OffscreenCanvas;
const ctxOf = (c: OC) => c.getContext('2d', { willReadFrequently: true })!;

export const offscreenRaster: Raster = {
  canvas: (w, h) => new OffscreenCanvas(w, h) as unknown as Canvas,
  ctx: (c) => ctxOf(c as unknown as OC) as unknown as Ctx2D,
  fromFrame(f: Frame) {
    const c = new OffscreenCanvas(f.width, f.height);
    ctxOf(c).putImageData(new ImageData(new Uint8ClampedArray(f.data), f.width, f.height), 0, 0);
    return c as unknown as Canvas;
  },
  toFrame(c) {
    const oc = c as unknown as OC, d = ctxOf(oc).getImageData(0, 0, oc.width, oc.height);
    return { width: d.width, height: d.height, data: d.data };
  },
  async encodeJpeg(c, quality) {
    const blob = await (c as unknown as OC).convertToBlob({ type: 'image/jpeg', quality });
    return blob ? new Uint8Array(await blob.arrayBuffer()) : null;
  },
  async decodeImage(bytes) {
    const bm = await createImageBitmap(new Blob([bytes as BlobPart], { type: 'image/jpeg' }));
    return bm as unknown as Drawable;
  },
};
