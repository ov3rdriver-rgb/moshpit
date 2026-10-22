// Vision host backed by MediaPipe Tasks (Apache-2.0), for render workers: the Face Landmarker's 478-point mesh and
// the multiclass selfie segmenter. Models and WASM come from `base` (the app serves them at
// moshpit-media://models/). Each model loads on first use; results are memoised by frame content.
import { FaceLandmarker, FilesetResolver, ImageSegmenter } from '@mediapipe/tasks-vision';
import type { FaceMesh, Frame, Vision } from '../src/types';
import { fingerprint } from '../src/util';

/** Chain the face-oval connections into one ordered loop of point indices. */
function ovalOrder(): number[] {
  const next = new Map(FaceLandmarker.FACE_LANDMARKS_FACE_OVAL.map((c) => [c.start, c.end]));
  const first = FaceLandmarker.FACE_LANDMARKS_FACE_OVAL[0].start, out = [first];
  for (let i = next.get(first); i !== undefined && i !== first && out.length < 200; i = next.get(i)) out.push(i);
  return out;
}

/** A small LRU memo of async results by key. */
function memo<T>(size: number) {
  const m = new Map<string, Promise<T>>();
  return (key: string, make: () => Promise<T>) => {
    let v = m.get(key);
    if (v) {
      m.delete(key);
    } else {
      v = make();
      v.catch(() => m.delete(key));
    }
    m.set(key, v);
    if (m.size > size) m.delete(m.keys().next().value!);
    return v;
  };
}

export function createMediapipeVision(base: string): Vision {
  let fileset: ReturnType<typeof FilesetResolver.forVisionTasks> | null = null;
  // Each task gets its own loader URL: the module-worker loader sets a global factory that one task consumes, and
  // a module import runs only once per URL.
  const files = (task: string) =>
    (fileset ??= FilesetResolver.forVisionTasks(`${base}/wasm`, true)).then((f) => ({ ...f, wasmLoaderPath: `${f.wasmLoaderPath}?task=${task}` }));
  let landmarker: Promise<FaceLandmarker> | null = null, segmenter: Promise<ImageSegmenter> | null = null;
  const lm = () =>
    (landmarker ??= files('face').then((f) =>
      FaceLandmarker.createFromOptions(f, { baseOptions: { modelAssetPath: `${base}/face_landmarker.task`, delegate: 'CPU' }, runningMode: 'IMAGE', numFaces: 4 }),
    ));
  const sg = () =>
    (segmenter ??= files('segment').then((f) =>
      ImageSegmenter.createFromOptions(f, {
        baseOptions: { modelAssetPath: `${base}/selfie_multiclass_256x256.tflite`, delegate: 'CPU' },
        runningMode: 'IMAGE', outputCategoryMask: true, outputConfidenceMasks: false,
      }),
    ));
  const oval = ovalOrder();
  const faceMemo = memo<FaceMesh[]>(32), segMemo = memo<Uint8Array>(32);
  const image = (f: Frame) => new ImageData(new Uint8ClampedArray(f.data), f.width, f.height);

  return {
    meshEdges: FaceLandmarker.FACE_LANDMARKS_TESSELATION.map((c) => [c.start, c.end] as [number, number]),
    faces: (f) =>
      faceMemo(fingerprint(f), async () => {
        const r = (await lm()).detect(image(f));
        return r.faceLandmarks.map((pts) => {
          const points = pts.map((p) => [p.x * f.width, p.y * f.height] as [number, number]);
          let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
          for (const [x, y] of points) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
          return { points, outline: oval.map((i) => points[i]), box: { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } };
        });
      }),
    segment: (f) =>
      segMemo(fingerprint(f), async () => {
        const r = (await sg()).segment(image(f));
        const mask = r.categoryMask!, out = mask.getAsUint8Array().slice();
        r.close();
        return out;
      }),
  };
}
