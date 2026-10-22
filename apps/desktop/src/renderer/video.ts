// Video frames for the renderer: one-off frames for scrubbing, and buffered streams for playback and export.
import type { StreamMsg, StreamRequest } from '../shared/api';
import type { MediaRef } from '../shared/project';

/** A size that covers W×H at the video's aspect (the engine then centre-crops it), rounded to even pixels. */
export function decodeSize(ref: MediaRef, W: number, H: number): [number, number] {
  const sc = Math.max(W / ref.width, H / ref.height);
  const even = (v: number) => Math.max(2, Math.round(v / 2) * 2);
  return [even(ref.width * sc), even(ref.height * sc)];
}

/** The video's first frame at comp rate `fps`, from its in-point. */
const inFrame = (ref: MediaRef, fps: number) => Math.round((ref.in ?? 0) * fps);

export interface VideoFrame {
  width: number;
  height: number;
  data: Uint8Array;
}

function request(ref: MediaRef, W: number, H: number, fps: number, start: number, useProxy: boolean, count?: number): StreamRequest {
  const [width, height] = decodeSize(ref, W, H);
  return { path: ref.path!, hash: ref.hash, useProxy, width, height, fps, start: inFrame(ref, fps) + start, count };
}

/** Decode one comp frame of a video (for scrubbing and stills). */
export async function videoFrame(ref: MediaRef, frame: number, W: number, H: number, fps: number, useProxy: boolean): Promise<VideoFrame> {
  const req = request(ref, W, H, fps, clampFrame(ref, frame, fps), useProxy);
  return { width: req.width, height: req.height, data: await window.moshpit.videoFrame(req) };
}

/** Videos hold their last frame past the end. */
function clampFrame(ref: MediaRef, frame: number, fps: number) {
  const last = Math.max(0, Math.floor((ref.video!.duration - (ref.in ?? 0)) * fps) - 1);
  return Math.min(Math.max(0, frame), last);
}

let streamIds = 0;
const portWaiters = new Map<number, (p: MessagePort) => void>();
window.addEventListener('message', (e) => {
  const id = (e.data as { moshpitStream?: number })?.moshpitStream;
  if (id !== undefined && e.ports[0]) {
    portWaiters.get(id)?.(e.ports[0]);
    portWaiters.delete(id);
  }
});

function openStream(req: StreamRequest): Promise<MessagePort> {
  const id = ++streamIds;
  return new Promise((res) => {
    portWaiters.set(id, res);
    window.moshpit.videoStream(req, id);
  });
}

/**
 * Sequential frames of one video at comp rate, decoded ahead into a bounded buffer.
 * `get` restarts the stream when asked for a frame outside the buffered window (a seek).
 */
export class VideoFeed {
  private frames = new Map<number, Uint8Array>();
  private waiters = new Map<number, ((f: Uint8Array | null) => void)[]>();
  private port: MessagePort | null = null;
  private from = 0;
  private next = 0;
  private ended = false;
  private size: [number, number];
  private generation = 0;
  private started = false;

  constructor(private ref: MediaRef, private W: number, private H: number, private fps: number, private useProxy: boolean, private ahead = 48) {
    this.size = decodeSize(ref, W, H);
  }

  get width() { return this.size[0]; }
  get height() { return this.size[1]; }

  private async restart(at: number) {
    this.close();
    const gen = ++this.generation;
    this.from = this.next = at;
    this.ended = false;
    const start = clampFrame(this.ref, at, this.fps);
    const port = await openStream(request(this.ref, this.W, this.H, this.fps, start, this.useProxy));
    if (gen !== this.generation) { port.postMessage({ close: true }); return; }
    this.port = port;
    port.onmessage = (e) => this.onMessage(e.data as StreamMsg, gen);
    port.postMessage({ credits: this.ahead });
  }

  private onMessage(m: StreamMsg, gen: number) {
    if (gen !== this.generation) return;
    if (m.t === 'frame') {
      const f = this.next++;
      const w = this.waiters.get(f);
      if (w) { this.waiters.delete(f); for (const r of w) r(m.data); this.port?.postMessage({ credits: 1 }); }
      else this.frames.set(f, m.data);
    } else {
      // At the end of the file, every later frame repeats the last one.
      this.ended = true;
      if (m.t === 'error') console.error(m.message);
      for (const [f, ws] of this.waiters) for (const r of ws) r(this.frames.get(Math.min(f, this.next - 1)) ?? null);
      this.waiters.clear();
    }
  }

  /** The frame's pixels; each frame is handed out once and then dropped from the buffer. */
  async get(frame: number): Promise<VideoFrame> {
    let data = this.frames.get(frame);
    if (data) {
      this.frames.delete(frame);
      this.port?.postMessage({ credits: 1 });
    } else if (this.ended && frame >= this.next) {
      data = await this.single(frame);
    } else {
      if (!this.started || frame < this.from || frame > this.next + this.ahead) {
        this.started = true;
        await this.restart(frame);
      }
      data = (await new Promise<Uint8Array | null>((r) => {
        const list = this.waiters.get(frame) ?? [];
        list.push(r);
        this.waiters.set(frame, list);
      })) ?? (await this.single(frame));
    }
    // Frames this one passed are no longer needed.
    for (const f of this.frames.keys()) if (f < frame) { this.frames.delete(f); this.port?.postMessage({ credits: 1 }); }
    this.from = Math.max(this.from, frame);
    return { width: this.size[0], height: this.size[1], data };
  }

  private async single(frame: number) {
    return (await videoFrame(this.ref, frame, this.W, this.H, this.fps, this.useProxy)).data;
  }

  close() {
    this.generation++;
    this.port?.postMessage({ close: true });
    this.port?.close();
    this.port = null;
    this.frames.clear();
    for (const ws of this.waiters.values()) for (const r of ws) r(null);
    this.waiters.clear();
  }
}
