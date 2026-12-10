// Fetch the MediaPipe models (Apache-2.0) into apps/desktop/resources/models/, and copy the tasks-vision WASM
// next to them, so face mesh and segmentation run fully offline. Checksums are pinned after the first fetch.
import { createHash } from 'node:crypto';
import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '../..');
const out = join(root, 'apps/desktop/resources/models');
const MODELS = {
  'face_landmarker.task': 'https://storage.googleapis.com/mediapipe-models/face_landmarker/face_landmarker/float16/1/face_landmarker.task',
  'selfie_multiclass_256x256.tflite': 'https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_multiclass_256x256/float32/latest/selfie_multiclass_256x256.tflite',
  // The short-range face detector (BlazeFace): boxes in a few ms, for face glitches that don't need the mesh.
  'blaze_face_short_range.tflite': 'https://storage.googleapis.com/mediapipe-models/face_detector/blaze_face_short_range/float16/1/blaze_face_short_range.tflite',
  // Objects (80 COCO kinds, EfficientDet-Lite0) and body pose (its landmarks model; people come from the object
  // detector), for the Blob tracker.
  'efficientdet_lite0.tflite': 'https://storage.googleapis.com/mediapipe-models/object_detector/efficientdet_lite0/float32/1/efficientdet_lite0.tflite',
  'pose_landmarker_lite.task': 'https://storage.googleapis.com/mediapipe-models/pose_landmarker/pose_landmarker_lite/float16/1/pose_landmarker_lite.task',
};
const pinsFile = join(dirname(fileURLToPath(import.meta.url)), 'pins.json');
const pins = existsSync(pinsFile) ? JSON.parse(await readFile(pinsFile, 'utf8')) : {};

await mkdir(out, { recursive: true });
for (const [name, url] of Object.entries(MODELS)) {
  const file = join(out, name);
  if (existsSync(file) && !process.argv.includes('--force')) continue;
  console.log(`Fetching ${name}…`);
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${name}: HTTP ${res.status}`);
  const bytes = Buffer.from(await res.arrayBuffer()), sha = createHash('sha256').update(bytes).digest('hex');
  if (pins[name] && pins[name] !== sha) throw new Error(`${name}: checksum ${sha} doesn't match the pinned ${pins[name]}.`);
  pins[name] = sha;
  await writeFile(file, bytes);
}
await writeFile(pinsFile, JSON.stringify(pins, null, 2) + '\n');

// The native app needs only the models (`--models-only`: no Node workspace installed, as in its CI build).
if (process.argv.includes('--models-only')) {
  console.log(`Models ready in ${out}`);
  process.exit(0);
}
// The WASM runtime from the installed @mediapipe/tasks-vision (module-worker build).
const wasm = join(root, 'packages/engine/node_modules/@mediapipe/tasks-vision/wasm');
await mkdir(join(out, 'wasm'), { recursive: true });
for (const f of ['vision_wasm_module_internal.js', 'vision_wasm_module_internal.wasm']) await copyFile(join(wasm, f), join(out, 'wasm', f));
console.log(`Models ready in ${out}`);
