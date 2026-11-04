// Playback: renders frames ahead across the worker pool and shows each at its time, dropping late ones.
import { buildRequest, draw, historyDepth, pool, previewFrames, previewLong, scheduleRender, setStatus, tryRun } from './controller';
import type { RenderOutput, RenderRequest } from './render/protocol';
import { audioTime, scrubAudio, startAudio, stopAudio } from './audio';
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
/** The frame due on screen at the last tick: renders for earlier frames are skipped. */
let due = 0;
/** Playback rate: 1 is normal; L doubles it, J plays backwards (negative). */
let speed = 1;
/**
 * Temporal effects (and carrying ones: Feedback, Datamosh bleed) render on one worker, in order, so its own stage
 * cache holds the frames they read back. Spread over the workers, a deep window (Slit-scan reads 16 frames) meant
 * copying most of it into each worker through the pool for every frame, which choked the main thread, made frames
 * late, and every cancelled frame cost the next one a rebuild of its history. The pool's stage service still covers
 * cold starts and gaps. `depth` is how far back the effects read.
 */
let temporal = false;
let depth = 0;
/** Temporal comps: the next frame to request. Frames go out strictly in sequence, so the history never has a gap. */
let nextReq = 0;
/**
 * The audio clock's last reading and when it last moved. An output device that has stalled (unplugged, or held
 * exclusively by another app) leaves the context "running" with its time stuck, and the picture would stick with
 * it: after STALL ms without movement the frame clock takes over, without sound.
 */
let audioLast = -1;
let audioMoved = 0;
const STALL = 400;
/** Playback counters, for the debug hook. */
/** Playback counters. renderMs is queue + render time per frame; workMs the workers' own render time. */
export const stats = { requested: 0, rendered: 0, stale: 0, failed: 0, decodeMs: 0, renderMs: 0, workMs: 0, cacheHits: 0, cacheMisses: 0 };
(globalThis as unknown as { __moshpitPlayer?: () => unknown }).__moshpitPlayer = () => ({ ...stats, queued: pool.queued, epoch, due, speed });

/** A copy of a request that only pre-renders (its video frames copied, as the originals are handed over). */
const prerenderOf = (req: RenderRequest): RenderRequest => ({
  ...req, prerender: true,
  videos: Object.fromEntries(Object.entries(req.videos).map(([k, v]) => [k, { ...v, data: v.data.slice(0) }])),
});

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
  const mine = epoch, f = feeds!, t0 = performance.now();
  let t1 = 0;
  stats.requested++;
  // Playback reads each video through a buffered sequential stream.
  // Backwards, video can't stream sequentially: decode single frames instead.
  // In order, the frames before this one are rendered (here or elsewhere), so one frame back is fetched; a play's
  // first frame gets the whole window, to start cold.
  buildRequest(s.project, comp.id, frame, previewLong(comp), false, speed < 0 ? previewFrames : (n) => f.get(n), temporal && frame !== f0 ? 1 : undefined)
    .then((req) => {
      // A new play, or a frame that fell due while its video was decoding, isn't worth rendering.
      // (A temporal comp renders every frame it asked for: a gap would cost the next frame a rebuild of its history.)
      if (mine !== epoch || (!temporal && frame < due)) throw new StaleRender();
      t1 = performance.now();
      stats.decodeMs += t1 - t0;
      // Temporal chains: runs of CHUNK frames go to one worker, so its stage cache holds their history.
      if (!temporal) return pool.render(req, 'play', frame);
      // Two jobs: any worker renders the chain up to the temporal step and shares it; worker 0 renders the frame in
      // full, in order, taking that input from the pool. The pre-render goes first so it's dispatched first.
      if (pool.size > 1) pool.render(prerenderOf(req), 'play', frame, 1 + (frame % (pool.size - 1))).catch(() => undefined);
      return pool.render(req, 'play', frame, 0);
    })
    .then(
      (o) => {
        slot.done = o;
        stats.rendered++;
        stats.renderMs += performance.now() - t1;
        stats.workMs += o.ms;
        stats.cacheHits += o.cache?.hits ?? 0;
        stats.cacheMisses += o.cache?.misses ?? 0;
      },
      (e) => {
        if (e instanceof StaleRender) stats.stale++;
        else {
          stats.failed++;
          console.error(e);
        }
      },
    );
}

function tick(now: number) {
  const s = store.getState();
  if (!s.playing) return;
  const { fps } = currentComp(s), r = playRange(s), back = speed < 0;
  // At normal speed with audio, the audio clock leads (picture follows sound); otherwise the frame clock does.
  let at = speed === 1 ? audioTime() : null;
  if (at !== null) {
    if (at !== audioLast) {
      audioLast = at;
      audioMoved = now;
    } else if (now - audioMoved > STALL) {
      f0 = Math.max(r.in, Math.floor(at * fps));
      t0 = now;
      stopAudio();
      at = null;
      setStatus('The audio output stalled: playing on without sound (is another app holding the audio device?)', 'err');
    }
  }
  let target = at !== null ? Math.floor(at * fps) : f0 + Math.floor(((now - t0) * fps * speed) / 1000);
  if (back ? target < r.in : target >= r.out) {
    // Loop: restart the clock at the loop's start (or its end, playing backwards).
    f0 = back ? r.out - 1 : r.in;
    t0 = now;
    target = f0;
    shown = back ? r.out : r.in - 1;
    nextReq = f0;
    renders.clear();
    pool.cancel('play');
    if (speed === 1) void startAudio(currentComp(s), clockSeconds, r.out / fps);
  }
  if (!back) target = Math.max(r.in, target);
  due = back ? -Infinity : target;
  // Frames already due but not started are too late to show: drop them so the queue never backs up. A temporal
  // comp gets a window of slack: a gap costs the next frame a rebuild of the missing history, so a late frame is
  // worth finishing unless it's further behind than the effects look back.
  if (!temporal || back) pool.cancel('play', (tag) => tag !== undefined && (back ? tag > target : tag < target));
  // Keep the pool busy with the next frames in the playing direction.
  const ahead = pool.size + 2;
  if (temporal && !back) {
    // In sequence, a few in flight: if the workers fall behind the clock the picture lags rather than skips.
    let inflight = 0;
    for (const slot of renders.values()) if (!slot.done) inflight++;
    while (nextReq < r.out && inflight < ahead) {
      if (!renders.has(nextReq)) {
        request(nextReq);
        inflight++;
      }
      nextReq++;
    }
  } else
    for (let i = 0; i < ahead; i++) {
      const f = target + (back ? -i : i);
      if (f >= r.in && f < r.out && !renders.has(f)) request(f);
    }
  // Show the finished frame nearest to now in the playing direction; anything skipped counts as dropped.
  let best: number | null = null;
  for (const [f, slot] of renders) {
    if (!slot.done) continue;
    const due = back ? f >= target && f < shown : f <= target && f > shown;
    if (due && (best === null || (back ? f < best : f > best))) best = f;
  }
  if (best !== null) {
    const out = renders.get(best)!.done!;
    draw(out);
    // Per-effect times for the rack, now and then (every frame would re-render the rack at the frame rate).
    store.setState({ frame: best, dropped: s.dropped + Math.max(0, Math.abs(best - shown) - 1), ...(best % 10 === 0 && out.times ? { times: out.times } : {}) });
    shown = best;
  }
  for (const f of renders.keys()) if (back ? f > Math.max(shown, target) : f < Math.min(shown, target)) renders.delete(f);
  raf = requestAnimationFrame(tick);
}

/**
 * J/K/L shuttle, as in editors: L plays forward (again: 2×, 4×, 8×), J plays backward (again: faster),
 * K stops. Audio plays at 1× forward only.
 */
export function shuttle(dir: -1 | 0 | 1) {
  const s = store.getState();
  if (dir === 0) return pause();
  const playing = s.playing;
  const next = playing && Math.sign(speed) === dir ? Math.max(-8, Math.min(8, speed * 2)) : dir;
  if (playing) pause();
  play(next);
}

/** Comp time (seconds) by the frame timer: where audio should join when it starts or restarts. */
function clockSeconds() {
  const fps = currentComp(store.getState()).fps;
  return (f0 + ((performance.now() - t0) * fps * speed) / 1000) / fps;
}

export function play(rate = 1) {
  let s = store.getState();
  if (s.playing) return;
  // A still comp is one frame: give it 4 seconds (as Mosh Pro does) so animators and feedback can play.
  if (currentComp(s).frames <= 1) {
    const c = currentComp(s);
    tryRun('comp.set', { comp: c.id, frames: Math.round(4 * c.fps) });
    if (currentComp(store.getState()).frames <= 1) return;
    setStatus('This was a single frame: made it 4 seconds long to play it (undo to go back)');
    s = store.getState();
  }
  const r = playRange(s);
  speed = rate;
  depth = historyDepth(currentComp(s));
  temporal = depth > 0;
  f0 = rate < 0 ? (s.frame > r.in && s.frame < r.out ? s.frame : r.out - 1) : s.frame >= r.in && s.frame < r.out - 1 ? s.frame : r.in;
  t0 = performance.now();
  audioLast = -1;
  audioMoved = t0;
  shown = rate < 0 ? f0 + 1 : f0 - 1;
  due = f0;
  nextReq = f0;
  renders.clear();
  epoch++;
  pool.cancel('play');
  feeds = new FeedSet(true, 48, depth + 1);
  // The window before the first frame, pre-rendered across the workers, so the first frame doesn't rebuild it alone.
  if (temporal) {
    const f = feeds, proj = s.project, cid = currentComp(s).id, long = previewLong(currentComp(s));
    for (let g = Math.max(0, f0 - depth); g < f0; g++)
      buildRequest(proj, cid, g, long, false, (n) => f.get(n), 1).then((r) => pool.render({ ...r, prerender: true }, 'play', g, pool.size > 1 ? 1 + (g % (pool.size - 1)) : 0)).catch(() => undefined);
  }
  store.setState({ playing: true, dropped: 0, frame: f0 });
  setStatus(rate === 1 ? 'Playing' : `Playing ${rate > 0 ? '' : 'backwards '}${Math.abs(rate)}×`);
  const comp = currentComp(s);
  if (rate === 1) void startAudio(comp, clockSeconds, r.out / comp.fps);
  raf = requestAnimationFrame(tick);
}

export function pause() {
  if (!store.getState().playing) return;
  cancelAnimationFrame(raf);
  epoch++;
  stopAudio();
  pool.cancel('play');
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
  // Hear where you are: a short snippet of the audio at the new position.
  const comp = currentComp(s);
  if (comp.audio.some((t) => t.clips.length)) void scrubAudio(comp, f / comp.fps);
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

// Mixing changes while playing (mute, solo, gain, moved clips) restart the audio at the current time.
store.subscribe((s, prev) => {
  if (!s.playing) return;
  const a = currentComp(s).audio, b = prev.project.comps.find((c) => c.id === s.compId)?.audio;
  if (a === b) return;
  const t = audioTime(), comp = currentComp(s);
  if (t !== null || a.some((x) => x.clips.length)) {
    // Hand the clock back to the frame timer at the current position while the new mix starts.
    f0 = Math.floor((t ?? s.frame / comp.fps) * comp.fps);
    t0 = performance.now();
    void startAudio(comp, clockSeconds, playRange(s).out / comp.fps);
  }
});
