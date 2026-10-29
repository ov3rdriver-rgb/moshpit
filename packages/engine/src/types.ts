/** RGBA8, not premultiplied. Row-major, 4 bytes per pixel. */
export interface Frame {
  width: number;
  height: number;
  data: Uint8ClampedArray;
}

export type Rng = () => number;

/**
 * The slice of the Canvas 2D API the engine draws with. The engine never touches
 * DOM globals; a host (OffscreenCanvas in workers / Electron) supplies a Raster.
 */
export interface Ctx2D {
  globalCompositeOperation: string;
  globalAlpha: number;
  fillStyle: string | Gradient2D;
  strokeStyle: string;
  lineWidth: number;
  lineCap: string;
  font: string;
  textBaseline: string;
  textAlign: string;
  shadowColor: string;
  shadowBlur: number;
  save(): void;
  restore(): void;
  translate(x: number, y: number): void;
  rotate(a: number): void;
  scale(x: number, y: number): void;
  drawImage(img: Drawable, ...args: number[]): void;
  fillRect(x: number, y: number, w: number, h: number): void;
  strokeRect(x: number, y: number, w: number, h: number): void;
  beginPath(): void;
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  arc(x: number, y: number, r: number, a0: number, a1: number): void;
  ellipse(x: number, y: number, rx: number, ry: number, rot: number, a0: number, a1: number): void;
  clip(): void;
  fill(): void;
  stroke(): void;
  measureText(t: string): { width: number };
  fillText(t: string, x: number, y: number): void;
  createLinearGradient(x0: number, y0: number, x1: number, y1: number): Gradient2D;
  createRadialGradient(x0: number, y0: number, r0: number, x1: number, y1: number, r1: number): Gradient2D;
}

/** A canvas gradient (assignable to fillStyle). */
export interface Gradient2D {
  addColorStop(offset: number, color: string): void;
}

/** Opaque host image (canvas or decoded bitmap). */
export interface Drawable {
  readonly width: number;
  readonly height: number;
}
export type Canvas = Drawable & { readonly __canvas?: true };

/** A frame living on the GPU (an opaque host handle). */
export interface GpuImage {
  readonly width: number;
  readonly height: number;
}

/** Extra data a shader reads: a float texture (`data0`, `data1`…) of `width` × `height` (default 1 row) RGBA texels, texelFetch'd by index. */
export interface GpuData {
  width: number;
  height?: number;
  data: Float32Array;
}

/**
 * The GPU a host offers (WebGL2 in workers). Shaders are GLSL ES 3.00 fragment bodies: they read the input with
 * `at(x, y)` / `texelFetch(src, …)` (pixel rows top-down, as in a Frame) or `texture(src, uv)` (bilinear, repeat),
 * get `size` (vec2) and `uniform`s, and write `o`.
 */
export interface Gpu {
  upload(f: Frame): GpuImage;
  download(img: GpuImage): Frame;
  /** `inputs`: more images, bound as `src1`, `src2`… (a blend's backdrop, for one). */
  run(input: GpuImage, shader: { id: string; frag: string }, uniforms: Record<string, number | number[]>, data?: GpuData[], inputs?: GpuImage[]): GpuImage;
  release(img: GpuImage): void;
}

/** A face found by the host's landmarker: its 478-point mesh (pixels), the face outline and a box. */
export interface FaceMesh {
  points: [number, number][];
  /** The face oval, in order (a closed polygon). */
  outline: [number, number][];
  box: { x: number; y: number; w: number; h: number };
}

/** Segmentation classes (MediaPipe's multiclass selfie model). */
export const SEG_CLASSES = ['background', 'hair', 'body skin', 'face skin', 'clothes', 'others'] as const;

/** Vision models a host can run (MediaPipe in workers). Absent: effects fall back to their classic finders. */
export interface Vision {
  faces(f: Frame): Promise<FaceMesh[]>;
  /** Face boxes alone, from the (much cheaper) detector, when the host has it: for glitches that don't need the mesh. */
  faceBoxes?(f: Frame): Promise<{ x: number; y: number; w: number; h: number }[]>;
  /** The mesh's edges (pairs of point indices), the same for every face. */
  meshEdges: [number, number][];
  /** One byte per pixel: the index into SEG_CLASSES (at the frame's size). */
  segment(f: Frame): Promise<Uint8Array>;
}

export interface Raster {
  /** Present when the host can run effects on the GPU. */
  gpu?: Gpu;
  /** Present when the host can run vision models (face mesh, segmentation). */
  vision?: Vision;
  canvas(w: number, h: number): Canvas;
  ctx(c: Canvas): Ctx2D;
  /** Same semantics as putImageData onto a fresh canvas. */
  fromFrame(f: Frame): Canvas;
  /** Same semantics as getImageData of the whole canvas. */
  toFrame(c: Canvas): Frame;
  encodeJpeg(c: Canvas, quality: number): Promise<Uint8Array | null>;
  /** Rejects when the bytes can't be decoded. */
  decodeImage(bytes: Uint8Array): Promise<Drawable>;
}

export interface Source {
  frame: Frame;
  canvas: Canvas;
}

export interface EffectContext {
  rng: Rng;
  /** longSide / 1024: scale for size params. */
  k: number;
  sources: Source[];
  raster: Raster;
  /** The frame index seed modes count from (clip-local; comp frame for a final chain). */
  frame: number;
  /**
   * Temporal effects only: this effect's input `n` frames ago (1 is the previous frame), or null before the
   * clip starts. Rendered on demand, so any frame renders the same on its own.
   */
  history?: (n: number) => Promise<Frame | null>;
  /**
   * Temporal effects only: this effect's own output `n` frames ago, when a worker already rendered it (it is
   * never rendered for this). Feedback-like effects carry on from it instead of replaying their window, so
   * playing and exporting in order run in real time; scrubbing to a frame cold still replays the window.
   */
  previous?: (n: number) => Promise<Frame | null>;
  /** Short status text shown under the effect (e.g. "2 faces"). */
  note(msg: string): void;
}
