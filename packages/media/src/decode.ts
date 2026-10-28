import { ffmpegBin, run, runToEnd } from './ffmpeg';

export interface DecodeOptions {
  width: number;
  height: number;
  /** Output frame rate: the source is resampled to the comp's rate. */
  fps: number;
  /** First frame, counted at `fps`. */
  start: number;
  /** Number of frames to read; omit to read to the end. */
  count?: number;
  /** Seek to the nearest earlier keyframe instead of the exact frame: instant on long-GOP files, approximate. */
  fast?: boolean;
}

const vf = (o: DecodeOptions) => `fps=${o.fps},scale=${o.width}:${o.height}:flags=bicubic`;

function args(path: string, o: DecodeOptions) {
  return [
    '-v', 'error', '-nostdin',
    // Seeking before -i is frame-accurate when transcoding, and fast.
    ...(o.start > 0 ? [...(o.fast ? ['-noaccurate_seek'] : []), '-ss', (o.start / o.fps).toFixed(6)] : []),
    '-i', path, '-an', '-vf', vf(o),
    ...(o.count !== undefined ? ['-frames:v', String(o.count)] : []),
    '-pix_fmt', 'rgba', '-f', 'rawvideo', 'pipe:1',
  ];
}

/**
 * Stream raw RGBA frames from a video. Iterate it; `close()` stops ffmpeg early.
 * Reading pauses ffmpeg when more than `ahead` frames are waiting, so memory stays bounded.
 */
export class FrameReader implements AsyncIterable<Uint8Array> {
  private proc;
  private frameBytes: number;
  /** The frame being filled from stdout chunks, and how much of it is there: one copy per frame. */
  private cur: Uint8Array | null = null;
  private filled = 0;
  private ready: Uint8Array[] = [];
  private waiters: ((r: IteratorResult<Uint8Array>) => void)[] = [];
  private failers: ((e: Error) => void)[] = [];
  private done = false;
  private error: Error | null = null;
  private stderr = '';

  constructor(path: string, opts: DecodeOptions, private ahead = 8) {
    this.frameBytes = opts.width * opts.height * 4;
    this.proc = run(ffmpegBin(), args(path, opts));
    this.proc.stdout.on('data', (b: Buffer) => this.onData(b));
    this.proc.stderr.on('data', (b: Buffer) => { this.stderr = (this.stderr + b).slice(-2000); });
    this.proc.on('error', (e) => this.finish(e));
    this.proc.on('close', (code, signal) => this.finish(code === 0 || signal ? null : new Error(`Decode failed: ${this.stderr.trim()}`)));
  }

  private onData(b: Buffer) {
    let at = 0;
    while (at < b.length) {
      this.cur ??= new Uint8Array(this.frameBytes);
      const n = Math.min(b.length - at, this.frameBytes - this.filled);
      this.cur.set(b.subarray(at, at + n), this.filled);
      this.filled += n;
      at += n;
      if (this.filled === this.frameBytes) {
        const frame = this.cur;
        this.cur = null;
        this.filled = 0;
        this.push(frame);
      }
    }
    if (this.ready.length >= this.ahead) this.proc.stdout.pause();
  }

  private push(f: Uint8Array) {
    const w = this.waiters.shift();
    this.failers.shift();
    if (w) w({ value: f, done: false });
    else this.ready.push(f);
  }

  private finish(e: Error | null) {
    if (this.done) return;
    this.done = true;
    this.error = e;
    for (const w of this.waiters) w({ value: undefined, done: true });
    if (e) for (const f of this.failers) f(e);
    this.waiters = [];
    this.failers = [];
  }

  next(): Promise<IteratorResult<Uint8Array>> {
    const f = this.ready.shift();
    if (this.ready.length < this.ahead) this.proc.stdout.resume();
    if (f) return Promise.resolve({ value: f, done: false });
    if (this.error) return Promise.reject(this.error);
    if (this.done) return Promise.resolve({ value: undefined, done: true });
    return new Promise((res, rej) => { this.waiters.push(res); this.failers.push(rej); });
  }

  close() {
    if (!this.done) this.proc.kill();
    this.finish(null);
  }

  [Symbol.asyncIterator]() {
    return { next: () => this.next(), return: async () => { this.close(); return { value: undefined, done: true as const }; } };
  }
}

/** Decode a single frame (for scrubbing while paused). */
export async function decodeFrame(path: string, o: Omit<DecodeOptions, 'count'>): Promise<Uint8Array> {
  const b = await runToEnd(ffmpegBin(), args(path, { ...o, count: 1 }));
  const n = o.width * o.height * 4;
  if (b.length < n) throw new Error(`No frame at ${o.start}.`);
  return new Uint8Array(b.buffer, b.byteOffset, n);
}

/** A horizontal filmstrip of `count` thumbnails, `height` pixels tall, as one PNG. */
export async function filmstrip(path: string, duration: number, count = 12, height = 48): Promise<Buffer> {
  const step = Math.max(duration / count, 0.04);
  return runToEnd(ffmpegBin(), [
    '-v', 'error', '-nostdin', '-i', path, '-an',
    '-vf', `fps=1/${step.toFixed(4)},scale=-2:${height},tile=${count}x1`, '-frames:v', '1', '-f', 'image2', '-c:v', 'png', 'pipe:1',
  ]);
}
