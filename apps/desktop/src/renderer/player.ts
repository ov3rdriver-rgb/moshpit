// Playback: renders frames ahead across the worker pool and shows each at its time, dropping late ones.
import { buildRequest, draw, pool, previewLong, scheduleRender, setStatus } from './controller';
import type { RenderOutput } from './render/protocol';
import { StaleRender } from './render/pool';
import { currentComp, store, type AppState } from './store';
import { FeedSet } from './video';

let raf = 0;
let t0 = 0;
let f0 = 0;
let shown = -1;
const renders = new Map<number, { done: RenderOutput | null }>();
let feeds: FeedSet | null = null;
/** Bumped on every play and pause, so requests from an earlier run never reach the pool. */
let epoch = 0;

/** The playback range: the loop region if set, else the whole comp. */
export function playRange(s: AppState = store.getState()) {
  const n = Math.max(1, currentComp(s).frames);
  const l = s.loop && s.loop.out > s.loop.in ? s.loop : { in: 0, out: n };
  return { in: Math.max(0, Math.min(l.in, n - 1)), out: Math.max(1, Math.min(l.out, n)) };
}

function request(frame: number) {
  const s = store.getState(), comp = currentComp(s);
  const slot: { done: RenderOutput | null } = { done: null };
  renders.set(frame, slot);
  const mine = epoch, f = feeds!;
  // Playback reads each video through a buffered sequential stream.
  buildRequest(s.project, comp.id, frame, previewLong(comp), false, (n) => f.get(n))
    .then((req) => {
      if (mine !== epoch) throw new StaleRender();
      return pool.render(req, 'play');
    })
    .then(
      (o) => {
        slot.done = o;
      },
      (e) => {
        if (!(e instanceof StaleRender)) console.error(e);
      },
    );
}

function tick(now: number) {
  const s = store.getState();
  if (!s.playing) return;
  const { fps } = currentComp(s), r = playRange(s);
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
  for (let f = target; f < Math.min(r.out, target + pool.size + 2); f++) if (!renders.has(f)) request(f);
  // Show the newest finished frame due by now; anything skipped over counts as dropped.
  let best = -1;
  for (const [f, slot] of renders) if (f <= target && f > shown && slot.done && f > best) best = f;
  if (best >= 0) {
    draw(renders.get(best)!.done!);
    store.setState({ frame: best, dropped: s.dropped + Math.max(0, best - shown - 1) });
    shown = best;
  }
  for (const f of renders.keys()) if (f < Math.min(shown, target)) renders.delete(f);
  raf = requestAnimationFrame(tick);
}

export function play() {
  const s = store.getState();
  if (s.playing || currentComp(s).frames <= 1) return;
  const r = playRange(s);
  f0 = s.frame >= r.in && s.frame < r.out - 1 ? s.frame : r.in;
  t0 = performance.now();
  shown = f0 - 1;
  renders.clear();
  epoch++;
  feeds = new FeedSet(true);
  store.setState({ playing: true, dropped: 0, frame: f0 });
  setStatus('Playing');
  raf = requestAnimationFrame(tick);
}

export function pause() {
  if (!store.getState().playing) return;
  cancelAnimationFrame(raf);
  epoch++;
  renders.clear();
  feeds?.close();
  feeds = null;
  const { dropped } = store.getState();
  store.setState({ playing: false });
  setStatus(dropped ? `Paused · ${dropped} frames dropped` : 'Paused');
  scheduleRender(0);
}

export const togglePlay = () => (store.getState().playing ? pause() : play());

/** Move the playhead. Scrubbing or jumping during playback pauses it, like an NLE. */
export function seek(frame: number) {
  const s = store.getState();
  const f = Math.max(0, Math.min(Math.round(frame), currentComp(s).frames - 1));
  if (s.playing) pause();
  store.setState({ frame: f });
  scheduleRender(0);
}

export const step = (d: number) => seek(store.getState().frame + d);

export function setLoop(edge: 'in' | 'out' | 'clear') {
  const s = store.getState(), r = playRange(s);
  if (edge === 'clear') store.setState({ loop: null });
  else if (edge === 'in') store.setState({ loop: { in: s.frame, out: Math.max(s.frame + 1, r.out) } });
  else store.setState({ loop: { in: Math.min(r.in, s.frame), out: s.frame + 1 } });
}

/** m:ss:ff timecode at the comp rate. */
export function timecode(frame: number, fps: number) {
  const f = Math.round(fps), sec = Math.floor(frame / fps);
  return `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, '0')}:${String(frame % f).padStart(2, '0')}`;
}
