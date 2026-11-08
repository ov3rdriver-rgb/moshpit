// References for the native vision models (native/crates/vision): MediaPipe Tasks itself (the host the Electron app
// renders with: host/vision.ts, mirrored here with the main-thread loader) on the app's sample pictures. Writes each input, its face meshes, face boxes and
// segmentation class mask, and the mesh's edges and outline order, to native/crates/vision/tests/oracle.
import { test } from 'vitest';
import { commands } from 'vitest/browser';
import { FaceDetector, FaceLandmarker, FilesetResolver, ImageSegmenter } from '@mediapipe/tasks-vision';
import { offscreenRaster } from '../host/offscreen';
import { importPresetV1, renderStill } from '../src';
import type { Frame, Vision } from '../src/types';
import { b64, png } from './png';

const OUT = '../../native/crates/vision/tests/oracle';
declare const __REPO__: string;
const MODELS = `/@fs/${__REPO__.replace(/\\/g, '/')}/apps/desktop/resources/models`;
// The package's classic (non-module) WASM build: the app ships the module build, for its workers.
const WASM = `/@fs/${__REPO__.replace(/\\/g, '/')}/node_modules/.pnpm/@mediapipe+tasks-vision@1.1.1/node_modules/@mediapipe/tasks-vision/wasm`;

/** The Electron app's sample portrait (apps/desktop/src/renderer/samples.ts). */
function portrait(): OffscreenCanvas {
  const W = 900, H = 1125, c = new OffscreenCanvas(W, H), x = c.getContext('2d')!;
  const g = x.createLinearGradient(0, 0, W, H);
  g.addColorStop(0, '#0f6c74');
  g.addColorStop(1, '#08262e');
  x.fillStyle = g;
  x.fillRect(0, 0, W, H);
  x.fillStyle = 'rgba(62,224,255,.18)';
  for (let i = 0; i < 9; i++) x.fillRect(0, i * 130 + 40, W, 26);
  x.fillStyle = '#1b1b26';
  x.beginPath();
  x.ellipse(W / 2, H * 1.02, W * 0.48, H * 0.3, 0, 0, Math.PI * 2);
  x.fill();
  x.fillStyle = '#d9a283';
  x.fillRect(W / 2 - 70, H * 0.6, 140, 170);
  x.fillStyle = '#2a1a16';
  x.beginPath();
  x.ellipse(W / 2, H * 0.37, W * 0.25, H * 0.25, 0, Math.PI, 0);
  x.fill();
  x.fillStyle = '#e0ac8a';
  x.beginPath();
  x.ellipse(W / 2, H * 0.43, W * 0.2, H * 0.2, 0, 0, Math.PI * 2);
  x.fill();
  x.fillStyle = '#2a1a16';
  x.beginPath();
  x.ellipse(W / 2, H * 0.27, W * 0.21, H * 0.07, 0, 0, Math.PI * 2);
  x.fill();
  x.fillStyle = '#1d1416';
  x.beginPath();
  x.ellipse(W / 2 - 62, H * 0.42, 20, 11, 0, 0, Math.PI * 2);
  x.ellipse(W / 2 + 62, H * 0.42, 20, 11, 0, 0, Math.PI * 2);
  x.fill();
  x.strokeStyle = '#9a4a4a';
  x.lineWidth = 8;
  x.lineCap = 'round';
  x.beginPath();
  x.moveTo(W / 2 - 45, H * 0.53);
  x.quadraticCurveTo(W / 2, H * 0.555, W / 2 + 45, H * 0.53);
  x.stroke();
  return c;
}

/** A crop of a canvas, scaled (another size and aspect for the same face). */
function crop(src: OffscreenCanvas, sx: number, sy: number, sw: number, sh: number, w: number, h: number): OffscreenCanvas {
  const c = new OffscreenCanvas(w, h);
  c.getContext('2d')!.drawImage(src, sx, sy, sw, sh, 0, 0, w, h);
  return c;
}

/** A frame with no face: a gradient with bars. */
function noFace(): OffscreenCanvas {
  const W = 640, H = 480, c = new OffscreenCanvas(W, H), x = c.getContext('2d')!;
  const g = x.createLinearGradient(0, 0, 0, H);
  g.addColorStop(0, '#13163a');
  g.addColorStop(1, '#ff8a5b');
  x.fillStyle = g;
  x.fillRect(0, 0, W, H);
  ['#ffffff', '#f5e94a', '#3ee0ff', '#41e06b'].forEach((col, i) => {
    x.fillStyle = col;
    x.fillRect(i * 160, H * 0.7, 160, H * 0.3);
  });
  return c;
}

const frameOf = (c: OffscreenCanvas): Frame => {
  const d = c.getContext('2d')!.getImageData(0, 0, c.width, c.height);
  return { width: c.width, height: c.height, data: new Uint8ClampedArray(d.data) };
};
const save = (name: string, bytes: Uint8Array) => commands.writeFile(`${OUT}/${name}`, b64(bytes), 'base64');

test('vision references', async () => {
  // As host/vision.ts: the same models and options, landmarks on the frame sampled to at most 640 px (nearest),
  // boxes at 320, segmentation on the whole frame.
  const files = await FilesetResolver.forVisionTasks(WASM);
  const lm = await FaceLandmarker.createFromOptions(files, { baseOptions: { modelAssetPath: `${MODELS}/face_landmarker.task`, delegate: 'CPU' }, runningMode: 'IMAGE', numFaces: 4 });
  const dt = await FaceDetector.createFromOptions(files, { baseOptions: { modelAssetPath: `${MODELS}/blaze_face_short_range.tflite`, delegate: 'CPU' }, runningMode: 'IMAGE', minDetectionConfidence: 0.5 });
  const sg = await ImageSegmenter.createFromOptions(files, { baseOptions: { modelAssetPath: `${MODELS}/selfie_multiclass_256x256.tflite`, delegate: 'CPU' }, runningMode: 'IMAGE', outputCategoryMask: true, outputConfidenceMasks: false });
  const shrink = (f: Frame, cap: number) => {
    const long = Math.max(f.width, f.height), step = Math.ceil(long / cap);
    if (step <= 1) return { img: new ImageData(new Uint8ClampedArray(f.data), f.width, f.height), up: 1 };
    const w = Math.max(1, Math.floor(f.width / step)), h = Math.max(1, Math.floor(f.height / step));
    const src = new Uint32Array(f.data.buffer, f.data.byteOffset, f.width * f.height), out = new Uint32Array(w * h);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) out[y * w + x] = src[y * step * f.width + x * step];
    return { img: new ImageData(new Uint8ClampedArray(out.buffer), w, h), up: step };
  };
  const v = {
    meshEdges: FaceLandmarker.FACE_LANDMARKS_TESSELATION.map((c) => [c.start, c.end]),
    faces: async (f: Frame) => lm.detect(shrink(f, 640).img).faceLandmarks.map((pts) => {
      const points = pts.map((q) => [q.x * f.width, q.y * f.height] as [number, number]);
      const xs = points.map((q) => q[0]), ys = points.map((q) => q[1]);
      const x0 = Math.min(...xs), y0 = Math.min(...ys);
      return { points, box: { x: x0, y: y0, w: Math.max(...xs) - x0, h: Math.max(...ys) - y0 } };
    }),
    faceBoxes: async (f: Frame) => {
      const { img, up } = shrink(f, 320);
      return dt.detect(img).detections.flatMap((d) => (d.boundingBox ? [{ x: d.boundingBox.originX * up, y: d.boundingBox.originY * up, w: d.boundingBox.width * up, h: d.boundingBox.height * up }] : []));
    },
    segment: async (f: Frame) => {
      const r = sg.segment(new ImageData(new Uint8ClampedArray(f.data), f.width, f.height));
      const out = r.categoryMask!.getAsUint8Array().slice();
      r.close();
      return out;
    },
  };
  const p = portrait();
  const cases: [string, OffscreenCanvas][] = [
    ['portrait', p],
    ['portrait-square', crop(p, 100, 150, 700, 700, 512, 512)],
    ['portrait-wide', crop(p, 0, 200, 900, 506, 960, 540)],
    ['noface', noFace()],
  ];
  const manifest: Record<string, unknown> = {};
  for (const [name, c] of cases) {
    const f = frameOf(c);
    await save(`${name}.png`, await png(f));
    const faces = await v.faces(f);
    const boxes = await v.faceBoxes(f);
    const seg = await v.segment(f);
    // The class mask as a PNG: the class index in red (0–5), opaque.
    const m = new Uint8ClampedArray(f.width * f.height * 4);
    for (let i = 0; i < seg.length; i++) {
      m[i * 4] = seg[i];
      m[i * 4 + 3] = 255;
    }
    await save(`${name}.seg.png`, await png({ width: f.width, height: f.height, data: m }));
    manifest[name] = { width: f.width, height: f.height, faces: faces.map((x) => ({ points: x.points, box: x.box })), boxes };
  }
  const oval = (() => {
    const next = new Map(FaceLandmarker.FACE_LANDMARKS_FACE_OVAL.map((c) => [c.start, c.end]));
    const first = FaceLandmarker.FACE_LANDMARKS_FACE_OVAL[0].start, out = [first];
    for (let i = next.get(first); i !== undefined && i !== first && out.length < 200; i = next.get(i)) out.push(i);
    return out;
  })();
  manifest.mesh = { edges: v.meshEdges, oval };

  // The effects that use vision, rendered by this engine with MediaPipe as its vision host, on the portrait.
  const vision: Vision = {
    meshEdges: v.meshEdges as [number, number][],
    faces: async (f) => (await v.faces(f)).map((m) => ({ ...m, outline: oval.map((i) => m.points[i]) })),
    faceBoxes: v.faceBoxes,
    segment: v.segment,
  };
  const raster = { ...offscreenRaster, vision };
  const FX: [string, [string, Record<string, unknown>][]][] = [
    ['tracker-mesh', [['tracker', { mode: 'face mesh' }]]],
    ['face-mesh-invert', [['face', { method: 'face mesh', action: 'invert' }]]],
    ['face-auto-pixelate', [['face', { method: 'auto', action: 'pixelate' }]]],
    ['cutout-person', [['cutout', { key: 'person (AI)', smooth: 0 }]]],
    ['cutout-clothes', [['cutout', { key: 'clothes (AI)', smooth: 0 }]]],
    ['track-face-mark', [['track', { what: 'face', action: 'mark' }]]],
  ];
  const effects = [];
  for (const [id, chain] of FX) {
    const still = importPresetV1({ app: 'moshpit', v: 1, seed: 7, aspect: 'first image', base: { mode: 'single', a: 0 }, stack: chain.map(([type, q]) => ({ type, on: true, p: q })) });
    const { frame: out, notes } = await renderStill(still, [frameOf(p)], raster, 900, 0);
    await save(`fx-${id}.png`, await png(out));
    effects.push({ id, still, notes });
  }
  manifest.effects = effects;
  await commands.writeFile(`${OUT}/manifest.json`, JSON.stringify(manifest));
});
