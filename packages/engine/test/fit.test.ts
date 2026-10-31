// Clip fit (where a source lands in the frame) and generators (pictures drawn from settings).
import { describe, expect, it } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import { drawGenerator, fitIsCover, fitRect, fitSources, fontFamily, generatorHash, makeFrame, type Frame } from '../src';

/** A 40×20 frame: red left half, blue right half, opaque. */
function halves(): Frame {
  const f = makeFrame(40, 20);
  for (let y = 0; y < 20; y++)
    for (let x = 0; x < 40; x++) {
      const i = (y * 40 + x) * 4;
      f.data[i] = x < 20 ? 255 : 0;
      f.data[i + 2] = x < 20 ? 0 : 255;
      f.data[i + 3] = 255;
    }
  return f;
}
const px = (f: Frame, x: number, y: number) => [
  ...f.data.subarray((y * f.width + x) * 4, (y * f.width + x) * 4 + 4),
];

describe('fit', () => {
  it('cover crops to the frame and contain letterboxes it', () => {
    const src = halves();
    const cover = fitSources([src], 20, 20, offscreenRaster)[0].frame;
    // Cover: the middle 20×20 of the 40×20 source, so the left half is red and the right blue.
    expect(px(cover, 2, 10).slice(0, 3)).toEqual([255, 0, 0]);
    expect(px(cover, 17, 10).slice(0, 3)).toEqual([0, 0, 255]);
    const contain = fitSources([src], 20, 20, offscreenRaster, {
      fit: 'contain',
      px: 0,
      py: 0,
      scale: 1,
      turn: 0,
    })[0].frame;
    // Contain: the whole source at 20×10 in the middle; above and below is transparent.
    expect(px(contain, 10, 1)[3]).toBe(0);
    expect(px(contain, 2, 10).slice(0, 3)).toEqual([255, 0, 0]);
    expect(px(contain, 17, 10).slice(0, 3)).toEqual([0, 0, 255]);
    expect(fitRect(40, 20, 20, 20, { fit: 'contain', px: 0, py: 0, scale: 1, turn: 0 })).toMatchObject({
      cx: 10,
      cy: 10,
      w: 20,
      h: 10,
    });
  });

  it('position, scale and rotation move the source; the plain cover is recognised', () => {
    const src = halves();
    const moved = fitSources([src], 20, 20, offscreenRaster, {
      fit: 'contain',
      px: 0.5,
      py: 0,
      scale: 1,
      turn: 0,
    })[0].frame;
    // The contained 20×10 strip shifted half a frame right: it now runs from x=10 (red) off the right edge; the far left is empty.
    expect(px(moved, 1, 10)[3]).toBe(0);
    expect(px(moved, 18, 10).slice(0, 3)).toEqual([255, 0, 0]);
    const small = fitSources([src], 20, 20, offscreenRaster, {
      fit: 'cover',
      px: 0,
      py: 0,
      scale: 0.5,
      turn: 0,
    })[0].frame;
    expect(px(small, 1, 1)[3]).toBe(0);
    expect(px(small, 10, 10)[3]).toBe(255);
    const turned = fitSources([src], 20, 20, offscreenRaster, {
      fit: 'contain',
      px: 0,
      py: 0,
      scale: 1,
      turn: 90,
    })[0].frame;
    // Rotated a quarter turn, the 20×10 strip stands upright: red on top, blue below.
    expect(px(turned, 10, 2).slice(0, 3)).toEqual([255, 0, 0]);
    expect(px(turned, 10, 17).slice(0, 3)).toEqual([0, 0, 255]);
    expect(px(turned, 2, 10)[3]).toBe(0);
    expect(fitIsCover({ fit: 'cover', px: 0, py: 0, scale: 1, turn: 0 })).toBe(true);
    expect(fitIsCover({ fit: 'cover', px: 0, py: 0, scale: 1.01, turn: 0 })).toBe(false);
  });
});

describe('generators', () => {
  const draw = (g: { type: string; params: Record<string, unknown> }, W = 64, H = 32) => {
    const c = new OffscreenCanvas(W, H),
      x = c.getContext('2d', { willReadFrequently: true })!;
    drawGenerator(x as never, W, H, g);
    const d = x.getImageData(0, 0, W, H);
    return { width: W, height: H, data: d.data } as Frame;
  };
  it('draws a solid, a gradient and text; the hash follows the settings', () => {
    const solid = draw({ type: 'solid', params: { color: '#00ff00' } });
    expect(px(solid, 5, 5)).toEqual([0, 255, 0, 255]);
    const grad = draw({ type: 'gradient', params: { from: '#000000', to: '#ffffff', angle: 0 } });
    expect(px(grad, 2, 16)[0]).toBeLessThan(40);
    expect(px(grad, 61, 16)[0]).toBeGreaterThan(215);
    const text = draw({ type: 'text', params: { text: 'MM', size: 400, color: '#ffffff' } }, 128, 64);
    let inked = 0;
    for (let i = 3; i < text.data.length; i += 4) if (text.data[i]) inked++;
    expect(inked).toBeGreaterThan(200);
    expect(inked).toBeLessThan(128 * 64);
    // The font is any name: family names are quoted for CSS, generics and stacks pass through, and a named
    // font draws differently from the generic fallback (the host's canvas has the system fonts).
    expect(fontFamily('Arial Black')).toBe('"Arial Black"');
    expect(fontFamily(' Serif ')).toBe('serif');
    expect(fontFamily('Impact, sans-serif')).toBe('Impact, sans-serif');
    expect(fontFamily('')).toBe('sans-serif');
    const mono = draw({ type: 'text', params: { text: 'MM', size: 400, color: '#ffffff', font: 'monospace' } }, 128, 64);
    expect(mono.data).not.toEqual(text.data);
    const a = generatorHash({ type: 'solid', params: { color: '#00ff00' } }, 64, 32);
    expect(a).toBe(generatorHash({ type: 'solid', params: { color: '#00ff00', alpha: 1 } }, 64, 32));
    expect(a).not.toBe(generatorHash({ type: 'solid', params: { color: '#00ff01' } }, 64, 32));
    expect(a).not.toBe(generatorHash({ type: 'solid', params: { color: '#00ff00' } }, 64, 33));
  });
});
