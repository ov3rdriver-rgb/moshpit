// Playback: renders frames ahead across the worker pool and shows each at its time, dropping late ones.
import type { Doc, MediaRef } from '../shared/project';
import { buildRequest, draw, pool, scheduleRender, setStatus, type VideoGetter } from './controller';
import type { RenderOutput } from './render/protocol';
import { store } from './store';
import { VideoFeed } from './video';

let raf = 0;
let t0 = 0;
let f0 = 0;
let shown = -1;
const renders = new Map<number, { done: RenderOutput | null; failed?: boolean }>();
const feeds = new Map<string, VideoFeed>();

const range = (s = store.getState()) => {
  const n = Math.max(1, s.doc.timing.frames);
  const l = s.loop && s.loop.out > s.loop.in ? s.loop : { in: 0, out: n };
  return { in: Math.max(0, Math.min(l.in, n - 1)), out: Math.max(1, Math.min(l.out, n)) };
};

const previewLong = (doc: Doc) => Math.round(doc.still.longSide / store.getState().proxy);

/** Playback reads each video sequentially through a buffered stream, rebuilt if size or source changes. */
const feedGetter: VideoGetter = async (ref: MediaRef, frame, W, H) => {
  const fps = store.getState().doc.timing.fps;
  const key = `${ref.id}:${ref.hash}:${ref.in ?? 0}:${W}x${H}:${fps}`;
  let feed = feeds.get(key);
  if (!feed) {
    for (const [k, f] of feeds) if (k.startsWith(ref.id + ':')) { f.close(); feeds.delete(k); }
    feed = new VideoFeed(ref, W, H, fps, Math.max(W, H) <= Math.max(ref.width, ref.height) / 2);
    feeds.set(key, feed);
  }
  return feed.get(frame);
};

function closeFeeds() {
  for (const f of feeds.values()) f.close();
  feeds.clear();
}

function request(frame: number) {
  const { doc } = store.getState();
  const slot: { done: RenderOutput | null; failed?: boolean } = { done: null };
  renders.set(frame, slot);
  buildRequest(doc, previewLong(doc), frame, false, feedGetter)
    .then((req) => pool.render(req, 'play'))
    .then((o) => { slot.done = o; }, (e) => { slot.failed = true; console.error(e); });
}

function tick(now: number) {
  const s = store.getState();
  if (!s.playing) return;
  const { fps } = s.doc.timing, r = range(s);
  let target = f0 + Math.floor(((now - t0) * fps) / 1000);
  if (target >= r.out) {
    // Loop: restart the clock at the loop start.
    f0 = r.in;
    t0 = now;
    target = r.in;
    shown = r.in - 1;
    renders.clear();
  }
  // Keep the pool busy with the next frames, in order (video streams read sequentially).
  const ahead = pool.size + 2;
  for (let f = target; f < Math.min(r.out, target + ahead); f++) if (!renders.has(f)) request(f);
  // Show the newest finished frame due by now; anything skipped over counts as dropped.
  let best = -1;
  for (const [f, slot] of renders) if (f <= target && f > shown && slot.done && f > best) best = f;
  if (best >= 0) {
    draw(renders.get(best)!.done!);
    const dropped = s.dropped + Math.max(0, best - shown - 1);
    shown = best;
    store.setState({ frame: best, dropped });
  }
  for (const f of renders.keys()) if (f < Math.min(shown, target)) renders.delete(f);
  raf = requestAnimationFrame(tick);
}

export function play() {
  const s = store.getState();
  if (s.playing || s.doc.timing.frames <= 1) return;
  const r = range(s);
  f0 = s.frame >= r.in && s.frame < r.out - 1 ? s.frame : r.in;
  t0 = performance.now();
  shown = f0 - 1;
  renders.clear();
  store.setState({ playing: true, dropped: 0, frame: f0 });
  setStatus('Playing');
  raf = requestAnimationFrame(tick);
}

export function pause() {
  if (!store.getState().playing) return;
  cancelAnimationFrame(raf);
  renders.clear();
  closeFeeds();
  const { dropped } = store.getState();
  store.setState({ playing: false });
  setStatus(dropped ? `Paused · ${dropped} frames dropped` : 'Paused');
  scheduleRender(0);
}

export const togglePlay = () => (store.getState().playing ? pause() : play());

export function seek(frame: number) {
  const s = store.getState();
  const f = Math.max(0, Math.min(Math.round(frame), s.doc.timing.frames - 1));
  store.setState({ frame: f });
  if (s.playing) {
    f0 = f;
    t0 = performance.now();
    shown = f - 1;
    renders.clear();
  } else scheduleRender(0);
}

export const step = (d: number) => seek(store.getState().frame + d);

export function setLoop(edge: 'in' | 'out' | 'clear') {
  const s = store.getState(), r = range(s);
  if (edge === 'clear') store.setState({ loop: null });
  else if (edge === 'in') store.setState({ loop: { in: s.frame, out: Math.max(s.frame + 1, r.out) } });
  else store.setState({ loop: { in: Math.min(r.in, s.frame), out: s.frame + 1 } });
}

/** Seconds as m:ss:ff timecode at the comp rate. */
export function timecode(frame: number, fps: number) {
  const f = Math.round(fps), sec = Math.floor(frame / fps);
  return `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, '0')}:${String(frame % f).padStart(2, '0')}`;
}

