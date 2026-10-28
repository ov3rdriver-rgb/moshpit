// Video frames for the renderer: one-off frames for scrubbing, and buffered streams for playback and export.
// Frames are addressed by the engine's VideoNeed: a media item, a frame index at the comp rate, and a size.
import type { MediaItem, VideoNeed } from '@moshpit/engine';
import type { StreamMsg, StreamRequest } from '../shared/api';
import { StaleRender } from './render/pool';

const request = (n: Pick<VideoNeed, 'media' | 'fps' | 'width' | 'height'>, start: number, useProxy: boolean): StreamRequest => ({
  path: n.media.path!, hash: n.media.hash, useProxy, width: n.width, height: n.height, fps: n.fps, start,
});

/** Previews decode the half-size proxy when they need at most half the source's pixels. */
export const proxyOk = (n: Pick<VideoNeed, 'media' | 'width' | 'height'>) =>
  Math.max(n.width, n.height) <= Math.max(n.media.width, n.media.height) / 2;

/** Decode one frame (scrubbing, stills, exports of a single frame). Previews take a keyframe when the proxy isn't ready. */
export async function decodeNeed(n: VideoNeed, useProxy: boolean): Promise<Uint8Array> {
  return window.moshpit.videoFrame({ ...request(n, n.index, useProxy), fast: useProxy });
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
 * Sequential frames of one video at one size and rate, decoded ahead into a bounded buffer.
 * `get` restarts the stream when asked for a frame outside the buffered window (a seek or a cut).
 */
export class VideoFeed {
  private frames = new Map<number, Uint8Array>();
  private waiters = new Map<number, ((f: Uint8Array | null) => void)[]>();
  private port: MessagePort | null = null;
  private from = 0;
  private next = 0;
  private ended = false;
  private started = false;
  /** The last `keep` frames handed out: temporal effects ask for them again (frames back from the current one). */
  private recent = new Map<number, Uint8Array>();
  private closed = false;
  private generation = 0;

  constructor(
    private n: { media: MediaItem; fps: number; width: number; height: number },
    private useProxy: boolean,
    private ahead = 48,
    private keep = 4,
  ) {}

  private async restart(at: number) {
    this.close();
    this.closed = false;
    const gen = ++this.generation;
    this.from = this.next = at;
    this.ended = false;
    const port = await openStream(request(this.n, at, this.useProxy));
    if (gen !== this.generation) {
      port.postMessage({ close: true });
      return;
    }
    this.port = port;
    port.onmessage = (e) => this.onMessage(e.data as StreamMsg, gen);
    port.postMessage({ credits: this.ahead });
  }

  private onMessage(m: StreamMsg, gen: number) {
    if (gen !== this.generation) return;
    if (m.t === 'frame') {
      const f = this.next++;
      const w = this.waiters.get(f);
      if (w) {
        this.waiters.delete(f);
        for (const r of w) r(m.data);
        this.port?.postMessage({ credits: 1 });
      } else this.frames.set(f, m.data);
    } else {
      // At the end of the file, later frames fall back to single decodes (which hold the last frame).
      this.ended = true;
      if (m.t === 'error') console.error(m.message);
      for (const ws of this.waiters.values()) for (const r of ws) r(null);
      this.waiters.clear();
    }
  }

  /** A frame's pixels; each frame is handed out once and then dropped from the buffer. */
  async get(index: number): Promise<Uint8Array> {
    // The same frame asked for again (a clip held on the last frame of its video, or two clips at one in-point).
    const again = this.recent.get(index);
    if (again) return again;
    let data = this.frames.get(index);
    if (data) {
      this.frames.delete(index);
      this.port?.postMessage({ credits: 1 });
    } else if (this.ended && (index >= this.next || index >= this.from)) {
      // The stream has finished: anything it didn't deliver comes from a one-off decode.
      data = await this.single(index);
    } else {
      if (!this.started || index < this.from || index > this.next + this.ahead) {
        this.started = true;
        await this.restart(index);
      }
      const gen = this.generation;
      const got = await new Promise<Uint8Array | null>((r) => {
        const list = this.waiters.get(index) ?? [];
        list.push(r);
        this.waiters.set(index, list);
      });
      // Closed or restarted while waiting: the request is stale. Only a stream that reached the end of
      // its file falls back to a one-off decode (which holds the last frame).
      if (!got && (this.closed || gen !== this.generation)) throw new StaleRender();
      data = got ?? (await this.single(index));
    }
    // Frames before this one are no longer needed.
    for (const f of this.frames.keys())
      if (f < index) {
        this.frames.delete(f);
        this.port?.postMessage({ credits: 1 });
      }
    this.from = Math.max(this.from, index);
    this.recent.set(index, data);
    while (this.recent.size > this.keep) this.recent.delete(this.recent.keys().next().value!);
    return data;
  }

  /** Whether `index` is in this stream's window, so reading it won't restart the stream. */
  serves(index: number) {
    return this.started && index >= this.from && index <= this.next + this.ahead;
  }

  private single(index: number) {
    return window.moshpit.videoFrame(request(this.n, index, this.useProxy));
  }

  close() {
    this.closed = true;
    this.recent.clear();
    this.generation++;
    this.port?.postMessage({ close: true });
    this.port?.close();
    this.port = null;
    this.frames.clear();
    for (const ws of this.waiters.values()) for (const r of ws) r(null);
    this.waiters.clear();
  }
}

/**
 * Streams for one render loop (playback or an export). Each distinct use of a video (the same file in two clips,
 * or twice in one clip at different in-points) gets its own sequential stream, so they don't keep restarting each other.
 */
export class FeedSet {
  private feeds = new Map<string, VideoFeed[]>();
  /** `keep`: frames each stream remembers after handing them out (one more than temporal effects read back). */
  constructor(private preview: boolean, private ahead = 48, private keep = 4) {}

  get(n: VideoNeed): Promise<Uint8Array> {
    const key = `${n.media.id}:${n.media.hash}:${n.width}x${n.height}@${n.fps}`;
    const list = this.feeds.get(key) ?? [];
    this.feeds.set(key, list);
    let f = list.find((x) => x.serves(n.index));
    if (!f) {
      if (list.length >= 4) list.shift()!.close();
      list.push((f = new VideoFeed(n, this.preview && proxyOk(n), this.ahead, this.keep)));
    }
    return f.get(n.index);
  }

  close() {
    for (const l of this.feeds.values()) for (const f of l) f.close();
    this.feeds.clear();
  }
}
