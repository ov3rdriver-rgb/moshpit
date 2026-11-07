// Probes of Chrome's canvas for the native canvas emulation: rotated and scaled image draws, opaque and at a
// global alpha, over an opaque background. Written to native/target/probe (not committed).
import { test } from 'vitest';
import { commands } from 'vitest/browser';
import { b64, png } from './png';

const OUT = '../../native/target/probe';

function pattern(w: number, h: number) {
  const d = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const j = (y * w + x) * 4;
      d[j] = (x * 7 + y * 3) & 255; d[j + 1] = (x * y) & 255; d[j + 2] = ((x ^ y) * 5) & 255; d[j + 3] = 255;
    }
  return new ImageData(d, w, h);
}

test('canvas probes', async () => {
  const W = 96, H = 72;
  const src = new OffscreenCanvas(W, H);
  src.getContext('2d')!.putImageData(pattern(W, H), 0, 0);
  const cases: [string, number, number, number][] = [
    ['rot5', 5, 1, 1], ['rot5-a95', 5, 1, 0.95], ['rot5-z106', 5, 1.06, 1], ['rot5-z106-a95', 5, 1.06, 0.95], ['z106-a95', 0, 1.06, 0.95], ['rot30', 30, 1, 1], ['rot5-a30', 5, 1, 0.3], ['rot5-a50', 5, 1, 0.5], ['rot5-a80', 5, 1, 0.8], ['rot5-a99', 5, 1, 0.99], ['rot5-a10', 5, 1, 0.1],
  ];
  for (const [name, rot, s, alpha] of cases) {
    const c = new OffscreenCanvas(W, H), x = c.getContext('2d', { willReadFrequently: true })!;
    x.fillStyle = '#204060';
    x.fillRect(0, 0, W, H);
    x.translate(W / 2, H / 2);
    x.rotate((rot * Math.PI) / 180);
    x.scale(s, s);
    x.globalAlpha = alpha;
    x.drawImage(src, -W / 2, -H / 2);
    const f = x.getImageData(0, 0, W, H);
    await commands.writeFile(`${OUT}/${name}.png`, b64(await png({ width: W, height: H, data: f.data })), 'base64');
  }
});
