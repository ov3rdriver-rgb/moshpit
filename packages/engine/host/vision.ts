// Vision host backed by MediaPipe Tasks (Apache-2.0), for render workers: the Face Landmarker's 478-point mesh and
// the multiclass selfie segmenter. Models and WASM come from `base` (the app serves them at
// moshpit-media://models/). Each model loads on first use; results are memoised by frame content.
import { FaceDetector, FaceLandmarker, FilesetResolver, ImageSegmenter } from '@mediapipe/tasks-vision';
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
  let landmarker: Promise<FaceLandmarker> | null = null, segmenter: Promise<ImageSegmenter> | null = null, detector: Promise<FaceDetector> | null = null;
  const dt = () =>
    (detector ??= files('detect').then((f) =>
      FaceDetector.createFromOptions(f, { baseOptions: { modelAssetPath: `${base}/blaze_face_short_range.tflite`, delegate: 'CPU' }, runningMode: 'IMAGE', minDetectionConfidence: 0.5 }),
    ));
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
  const faceMemo = memo<FaceMesh[]>(32), segMemo = memo<Uint8Array>(32), boxMemo = memo<{ x: number; y: number; w: number; h: number }[]>(32);
  const image = (f: Frame) => new ImageData(new Uint8ClampedArray(f.data), f.width, f.height);
  /**
   * The frame sampled down to at most `cap` pixels on the long side (nearest pixel), and the factor to scale
   * results back up. The models look at 128–256 px internally; handing them the full frame only costs the copy
   * and the per-pixel conversion, which at 1080p is most of the time.
   */
  const shrink = (f: Frame, cap: number): { img: ImageData; up: number } => {
    const long = Math.max(f.width, f.height), step = Math.ceil(long / cap);
    if (step <= 1) return { img: image(f), up: 1 };
    const w = Math.max(1, Math.floor(f.width / step)), h = Math.max(1, Math.floor(f.height / step));
    const src = new Uint32Array(f.data.buffer, f.data.byteOffset, f.width * f.height), out = new Uint32Array(w * h);
    for (let y = 0; y < h; y++) {
      const row = y * step * f.width;
      for (let x = 0; x < w; x++) out[y * w + x] = src[row + x * step];
    }
    return { img: new ImageData(new Uint8ClampedArray(out.buffer), w, h), up: step };
  };

  return {
    meshEdges: FaceLandmarker.FACE_LANDMARKS_TESSELATION.map((c) => [c.start, c.end] as [number, number]),
    faces: (f) =>
      faceMemo(fingerprint(f), async () => {
        const { img } = shrink(f, 640);
        const r = (await lm()).detect(img);
        return r.faceLandmarks.map((pts) => {
          // Landmarks are normalised: the frame's own size puts them back.
          const points = pts.map((p) => [p.x * f.width, p.y * f.height] as [number, number]);
          let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
          for (const [x, y] of points) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
          return { points, outline: oval.map((i) => points[i]), box: { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } };
        });
      }),
    faceBoxes: (f) =>
      boxMemo(fingerprint(f), async () => {
        const { img, up } = shrink(f, 320);
        const r = (await dt()).detect(img);
        return r.detections.flatMap((d) => (d.boundingBox ? [{ x: d.boundingBox.originX * up, y: d.boundingBox.originY * up, w: d.boundingBox.width * up, h: d.boundingBox.height * up }] : []));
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
