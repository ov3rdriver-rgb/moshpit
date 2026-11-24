// References for the native object detector and pose model (native/crates/vision/src/detect.rs): MediaPipe Tasks'
// ObjectDetector (EfficientDet-Lite0) and PoseLandmarker on drawn scenes. Writes each input and the results to
// native/crates/vision/tests/oracle/detect.json. Run alone: `npx vitest run --config vitest.oracle.config.ts
// oracle/detect.oracle.ts` (needs `pnpm models`).
import { test } from 'vitest';
import { commands } from 'vitest/browser';
import { FilesetResolver, ObjectDetector, PoseLandmarker } from '@mediapipe/tasks-vision';
import type { Frame } from '../src/types';
import { b64, png } from './png';

const OUT = '../../native/crates/vision/tests/oracle';
declare const __REPO__: string;
const MODELS = `/@fs/${__REPO__.replace(/\\/g, '/')}/apps/desktop/resources/models`;
const WASM = `/@fs/${__REPO__.replace(/\\/g, '/')}/node_modules/.pnpm/@mediapipe+tasks-vision@1.1.1/node_modules/@mediapipe/tasks-vision/wasm`;

/** A street corner: a stop sign, a traffic light, a clock, a ball, a car shape. */
function street(): OffscreenCanvas {
  const W = 960, H = 640, c = new OffscreenCanvas(W, H), x = c.getContext('2d')!;
  const g = x.createLinearGradient(0, 0, 0, H);
  g.addColorStop(0, '#8fc4ea');
  g.addColorStop(0.6, '#d8e6ef');
  g.addColorStop(0.6, '#6b6b6b');
  g.addColorStop(1, '#3d3d3d');
  x.fillStyle = g;
  x.fillRect(0, 0, W, H);
  // The stop sign: a red octagon on a pole.
  x.fillStyle = '#777';
  x.fillRect(196, 300, 14, 300);
  x.fillStyle = '#c8102e';
  x.beginPath();
  for (let i = 0; i < 8; i++) {
    const a = Math.PI / 8 + (i * Math.PI) / 4;
    x.lineTo(203 + Math.cos(a) * 120, 220 + Math.sin(a) * 120);
  }
  x.closePath();
  x.fill();
  x.strokeStyle = '#fff';
  x.lineWidth = 8;
  x.stroke();
  x.fillStyle = '#fff';
  x.font = 'bold 66px Arial, sans-serif';
  x.textAlign = 'center';
  x.textBaseline = 'middle';
  x.fillText('STOP', 203, 222);
  // The traffic light.
  x.fillStyle = '#222';
  x.fillRect(470, 60, 90, 240);
  x.fillRect(508, 300, 14, 300);
  ['#ff2a1a', '#4a3a10', '#1a3a1a'].forEach((col, i) => {
    x.fillStyle = col;
    x.beginPath();
    x.arc(515, 105 + i * 75, 30, 0, Math.PI * 2);
    x.fill();
  });
  // A wall clock.
  x.fillStyle = '#f4f4f4';
  x.strokeStyle = '#222';
  x.lineWidth = 10;
  x.beginPath();
  x.arc(800, 160, 100, 0, Math.PI * 2);
  x.fill();
  x.stroke();
  x.lineWidth = 3;
  for (let i = 0; i < 12; i++) {
    const a = (i * Math.PI) / 6;
    x.beginPath();
    x.moveTo(800 + Math.cos(a) * 80, 160 + Math.sin(a) * 80);
    x.lineTo(800 + Math.cos(a) * 92, 160 + Math.sin(a) * 92);
    x.stroke();
  }
  x.lineWidth = 8;
  x.beginPath();
  x.moveTo(800, 160);
  x.lineTo(800, 90);
  x.moveTo(800, 160);
  x.lineTo(850, 175);
  x.stroke();
  // A football on the road.
  x.fillStyle = '#fff';
  x.beginPath();
  x.arc(760, 520, 60, 0, Math.PI * 2);
  x.fill();
  x.fillStyle = '#111';
  for (const [dx, dy] of [[0, 0], [-38, -28], [38, -28], [-26, 40], [26, 40]]) {
    x.beginPath();
    for (let i = 0; i < 5; i++) {
      const a = -Math.PI / 2 + (i * 2 * Math.PI) / 5;
      x.lineTo(760 + dx + Math.cos(a) * 17, 520 + dy + Math.sin(a) * 17);
    }
    x.fill();
  }
  return c;
}

/** A stick figure standing, arms out: a body for the pose model. */
function figure(): OffscreenCanvas {
  const W = 640, H = 800, c = new OffscreenCanvas(W, H), x = c.getContext('2d')!;
  x.fillStyle = '#e9e4da';
  x.fillRect(0, 0, W, H);
  x.fillStyle = '#d2a07c';
  x.beginPath();
  x.ellipse(320, 130, 52, 64, 0, 0, Math.PI * 2);
  x.fill();
  x.fillStyle = '#2b2b2b';
  x.beginPath();
  x.ellipse(300, 125, 7, 5, 0, 0, Math.PI * 2);
  x.ellipse(340, 125, 7, 5, 0, 0, Math.PI * 2);
  x.fill();
  x.fillStyle = '#2f5d9a';
  x.fillRect(255, 200, 130, 230);
  x.lineCap = 'round';
  x.strokeStyle = '#2f5d9a';
  x.lineWidth = 40;
  x.beginPath();
  x.moveTo(265, 220);
  x.lineTo(150, 330);
  x.lineTo(110, 440);
  x.moveTo(375, 220);
  x.lineTo(490, 330);
  x.lineTo(530, 440);
  x.stroke();
  x.strokeStyle = '#333';
  x.lineWidth = 50;
  x.beginPath();
  x.moveTo(290, 430);
  x.lineTo(270, 590);
  x.lineTo(260, 740);
  x.moveTo(350, 430);
  x.lineTo(370, 590);
  x.lineTo(380, 740);
  x.stroke();
  return c;
}

const frameOf = (c: OffscreenCanvas): Frame => {
  const d = c.getContext('2d')!.getImageData(0, 0, c.width, c.height);
  return { width: c.width, height: c.height, data: new Uint8ClampedArray(d.data) };
};
const save = (name: string, bytes: Uint8Array) => commands.writeFile(`${OUT}/${name}`, b64(bytes), 'base64');

test('object and pose references', async () => {
  const files = await FilesetResolver.forVisionTasks(WASM);
  const od = await ObjectDetector.createFromOptions(files, { baseOptions: { modelAssetPath: `${MODELS}/efficientdet_lite0.tflite`, delegate: 'CPU' }, runningMode: 'IMAGE', scoreThreshold: 0.1, maxResults: 25 });
  const pl = await PoseLandmarker.createFromOptions(files, { baseOptions: { modelAssetPath: `${MODELS}/pose_landmarker_lite.task`, delegate: 'CPU' }, runningMode: 'IMAGE', numPoses: 4 });
  const wide = new OffscreenCanvas(960, 400);
  wide.getContext('2d')!.drawImage(street(), 0, 120, 960, 400, 0, 0, 960, 400);
  const cases: [string, OffscreenCanvas][] = [['street', street()], ['street-wide', wide], ['figure', figure()]];
  const out: Record<string, unknown> = {};
  for (const [name, c] of cases) {
    const f = frameOf(c);
    await save(`${name}.png`, await png(f));
    const img = new ImageData(new Uint8ClampedArray(f.data), f.width, f.height);
    const objects = od.detect(img).detections.map((d) => ({
      class: d.categories[0].index,
      label: d.categories[0].categoryName,
      score: d.categories[0].score,
      box: [d.boundingBox!.originX, d.boundingBox!.originY, d.boundingBox!.width, d.boundingBox!.height],
    }));
    const poses = pl.detect(img).landmarks.map((pts) => pts.map((q) => [q.x * f.width, q.y * f.height, q.visibility ?? 0]));
    out[name] = { width: f.width, height: f.height, objects, poses };
  }
  await commands.writeFile(`${OUT}/detect.json`, JSON.stringify(out, null, 1));
});
