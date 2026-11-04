// Background export queue: renders a comp frame by frame in the pool and streams frames to an ffmpeg encoder in main.
// Also resamples a range into a new media item (a ProRes 4444 file) the same way.
import type { Clip, Comp } from '@moshpit/engine';
import { FORMATS, type AudioInput, type EncodeOptions, type ExportFormat } from '@moshpit/media/types';
import { audibleClips, audioFades, audioSpan, freezeStale, locateClip, type Project } from '@moshpit/project';
import { basename, dirname } from '../shared/paths';
import { buildRequest, compSize, errMsg, exportPng, historyDepth, MAX_EXPORT, pool, prepareVideo, setStatus, targetClip, tryRun } from './controller';
import { registerVideo } from './media';
import { playRange } from './player';
import { actions, currentComp, store, type ExportFormatId, type ExportJob } from './store';
import { FeedSet } from './video';

export const EXPORT_FORMATS: { id: ExportFormatId; label: string }[] = [
  { id: 'png', label: 'PNG (this frame)' },
  ...(Object.entries(FORMATS) as [ExportFormat, (typeof FORMATS)[ExportFormat]][]).map(([id, f]) => ({ id, label: f.label })),
];

/** The comp's audible audio clips inside the range, as pieces for the encoder's mix. */
function mixdown(p: Project, comp: Comp, range: { in: number; out: number }): AudioInput[] {
  const fps = comp.fps, r0 = range.in / fps, r1 = range.out / fps;
  return audibleClips(comp).flatMap(({ clip, gain }) => {
    const m = p.media.find((x) => x.id === clip.media);
    // A clip plays on past its end under a transition on its picture (its fades then cross with the picture's).
    const { fadeIn, fadeOut, tail } = audioFades(p, comp, clip);
    const s0 = clip.start / fps, s1 = (clip.start + clip.length) / fps + tail;
    const from = Math.max(r0, s0), to = Math.min(r1, s1);
    if (!m?.path || to <= from) return [];
    const span = audioSpan(clip, m.audio?.duration ?? m.video?.duration ?? Infinity, from - s0, to - s0);
    if (!span) return [];
    return [{
      path: m.path, start: span.start, at: from - r0, duration: span.duration, gain, speed: span.speed, reverse: span.reverse,
      ...(fadeIn || fadeOut ? { fades: { fadeIn, fadeOut, offset: from - s0, length: s1 - s0 } } : {}),
    }];
  });
}

/** A video's own sound under its picture clip, at the clip's speed and direction, over the export range. */
function videoSound(m: { path?: string; video?: { duration: number } }, s: { in?: number }, c: Clip, range: { in: number; out: number }, fps: number): AudioInput[] {
  const from = (range.in - c.start) / fps, to = (range.out - c.start) / fps;
  const span = audioSpan({ in: s.in ?? 0, speed: c.speed, reverse: c.reverse }, m.video?.duration ?? Infinity, from, Math.max(from, to));
  return span && m.path ? [{ path: m.path, start: span.start, at: 0, duration: span.duration, gain: 1, speed: span.speed, reverse: span.reverse }] : [];
}

interface Task {
  job: ExportJob;
  project: Project;
  compId: string;
  format: ExportFormat;
  long: number;
  range: { in: number; out: number };
  out: string;
  audio: 'tracks' | 'video' | 'none';
  cancelled: boolean;
  /** Render one track's own picture (a freeze) instead of the comp. */
  onlyTrack?: string;
  /** The word for a finished job in the status bar (default: Exported / Resampled). */
  verb?: string;
  /** Runs after a successful encode. */
  then?: () => Promise<void>;
  /** Told how the job ended (undefined: done; else the error). */
  settle?: (err?: Error) => void;
}

let nextId = 1;
const tasks: Task[] = [];
let running = false;

function update(id: number, patch: Partial<ExportJob>) {
  store.setState((s) => ({ jobs: s.jobs.map((j) => (j.id === id ? { ...j, ...patch } : j)) }));
}

function enqueue(t: Omit<Task, 'job' | 'cancelled'>, name: string, format: ExportJob['format']) {
  const job: ExportJob = { id: nextId++, name, format, frames: t.range.out - t.range.in, done: 0, state: 'queued' };
  tasks.push({ ...t, job, cancelled: false });
  store.setState((s) => ({ jobs: [...s.jobs, job] }));
  void pump();
}

/** Queue an export of the current comp (loop region if set) in the chosen format. */
export async function queueExport() {
  const s = store.getState(), format = s.exportFormat, comp = currentComp(s);
  if (format === 'png') return exportPng();
  const f = FORMATS[format];
  const picked = await window.moshpit.pickExportPath(`moshpit-${comp.seed}.${f.ext}`, f.ext);
  if (!picked) return setStatus('Export cancelled');
  // A PNG sequence goes next to the chosen name as name_00000.png, name_00001.png, …
  const out = format === 'png-seq' ? `${dirname(picked)}/${basename(picked).replace(/\.png$/i, '')}_%05d.png` : picked;
  enqueue({ project: s.project, compId: comp.id, format, long: Math.min(MAX_EXPORT, s.exportSize || comp.longSide), range: playRange(s), out, audio: s.exportAudio }, basename(picked), format);
}

/**
 * Consolidate (Ctrl/Cmd+J, Ableton's): render the selected clip's span (the loop, if one is set) into a new video
 * and make it the clip's only source, so the look is baked and the chain can start again.
 */
export function consolidateSelected() {
  const s = store.getState(), clip = targetClip();
  if (!clip) return setStatus('Select a clip to consolidate.', 'err');
  const k = locateClip(s.project, clip).clip;
  const range = s.loop ?? { in: k.start, out: k.start + k.length };
  setStatus(`Consolidating ${range.out - range.in} frames into a new source…`, 'busy');
  return resampleRange(range, 'replace');
}

/**
 * Resample the loop region (or whole comp) into a new video media item: rendered to ProRes 4444 with alpha in the
 * app's cache, then put into the target clip like a frame resample. Its params are recorded so it can be remade.
 */
export async function resampleRange(over?: { in: number; out: number }, modeOverride?: 'add' | 'replace' | 'first') {
  const s = store.getState(), comp = currentComp(s), clip = targetClip();
  if (comp.frames <= 1) return setStatus('Resampling a range needs a comp longer than one frame.', 'err');
  if (!clip) return setStatus('Select a clip to resample into.', 'err');
  const range = over ?? playRange(s), mode = modeOverride ?? s.resampleMode;
  const out = await window.moshpit.resamplePath(`resample-${comp.seed}-${range.in}-${range.out}`);
  enqueue(
    {
      project: s.project, compId: comp.id, format: 'prores4444', long: comp.longSide, range, out, audio: 'none',
      then: async () => {
        const [f] = await window.moshpit.readMedia([out]);
        if (f?.kind !== 'video') throw new Error('The resampled file could not be read.');
        const ref = { ...registerVideo(f), origin: 'resample' as const, resample: { comp: comp.id, from: range.in, to: range.out, seed: comp.seed } };
        const key = `resample:${ref.id}`;
        actions.run('media.add', { item: ref }, key);
        actions.run('resample.apply', { clip, media: ref.id, mode }, key);
        actions.endGesture();
        prepareVideo(ref);
      },
    },
    `${basename(out)} (resample)`,
    'resample',
  );
}

/**
 * Freeze a track (Ableton's): render its own picture over the span of its clips to a ProRes 4444 video in the
 * app's cache, then play that in place of the clips. The track's mute, solo, blend and opacity stay live; its
 * clips refuse edits until it is unfrozen (the snowflake again, or any edit, which asks).
 */
export async function freezeTrack(trackId: string) {
  const s = store.getState(), comp = currentComp(s), track = comp.tracks.find((t) => t.id === trackId);
  if (!track) return;
  // Frozen and still matching: thaw. Frozen but stale (what it depended on changed): render it again.
  const stale = !!track.frozen && freezeStale(s.project, trackId);
  if (track.frozen && !stale) return tryRun('track.freeze', { track: trackId });
  const clips = track.clips.filter((c) => !c.disabled);
  if (!clips.length) return setStatus(`${track.name} has no clips to freeze.`, 'err');
  const from = Math.min(...clips.map((c) => c.start)), to = Math.min(comp.frames, Math.max(...clips.map((c) => c.start + c.length)));
  if (to <= from) return setStatus(`${track.name} has nothing inside the comp to freeze.`, 'err');
  const out = await window.moshpit.resamplePath(`freeze-${track.name}-${from}-${to}-${Date.now()}`);
  setStatus(`${stale ? 'Refreezing' : 'Freezing'} ${track.name}: ${to - from} frames…`, 'busy');
  // A refreeze renders the track's clips, not its old video: the job sees the track thawed.
  const project: Project = stale ? { ...s.project, comps: s.project.comps.map((c) => (c.id !== comp.id ? c : { ...c, tracks: c.tracks.map((t) => (t.id !== trackId ? t : { ...t, frozen: undefined })) })) } : s.project;
  enqueue(
    {
      project, compId: comp.id, format: 'prores4444', long: comp.longSide, range: { in: from, out: to }, out, audio: 'none', onlyTrack: trackId, verb: stale ? 'Refrozen' : 'Frozen',
      then: async () => {
        const [f] = await window.moshpit.readMedia([out]);
        if (f?.kind !== 'video') throw new Error('The frozen video could not be read.');
        const ref = { ...registerVideo(f), name: `${track.name} (frozen)`, origin: 'freeze' as const };
        const key = `freeze:${ref.id}`;
        actions.run('media.add', { item: ref }, key);
        actions.run('track.freeze', { track: trackId, media: ref.id, from, to }, key);
        actions.endGesture();
        prepareVideo(ref);
      },
    },
    track.name,
    'resample',
  );
}

/** Flatten a frozen track (right-click on its ❄): the rendered video becomes its one clip, for good. */
export function flattenTrack(trackId: string) {
  const track = currentComp(store.getState()).tracks.find((t) => t.id === trackId);
  if (!track) return;
  if (!track.frozen) return setStatus(`${track.name} isn't frozen. Freeze it first (❄), then right-click the ❄ to flatten it.`, 'err');
  if (!window.confirm(`Flatten ${track.name}? Its rendered video becomes the track's only clip, and its clips, transitions and insert go for good (Ctrl+Z brings them back).`)) return;
  const id = tryRun<string>('track.flatten', { track: trackId });
  if (id) {
    actions.selectClip(id);
    setStatus(`Flattened ${track.name}: the rendered video is now its clip.`);
  }
}

/**
 * Export a comp range to a file and wait for it (the command line uses this). `onFrame` hears progress.
 */
export function exportTo(
  o: { project: Project; compId: string; format: ExportFormat; long: number; range: { in: number; out: number }; out: string; audio?: Task['audio'] },
  onProgress?: (done: number, of: number) => void,
): Promise<void> {
  return new Promise((resolve, reject) => {
    const off = onProgress ? store.subscribe((s) => { const j = s.jobs.at(-1); if (j && j.state === 'running') onProgress(j.done, j.frames); }) : undefined;
    enqueue(
      { ...o, audio: o.audio ?? 'tracks', settle: (err) => { off?.(); if (err) reject(err); else resolve(); } },
      basename(o.out), o.format,
    );
  });
}

export async function cancelExport(id: number) {
  const t = tasks.find((x) => x.job.id === id);
  if (!t) return;
  t.cancelled = true;
  if (t.job.state === 'queued') {
    tasks.splice(tasks.indexOf(t), 1);
    update(id, { state: 'cancelled' });
  }
}

export const clearFinished = () =>
  store.setState((s) => ({ jobs: s.jobs.filter((j) => j.state === 'queued' || j.state === 'running') }));

async function pump() {
  if (running) return;
  running = true;
  try {
    while (tasks.length) {
      await run(tasks[0]);
      tasks.shift();
    }
  } finally {
    running = false;
  }
}

async function run(t: Task) {
  const { job, project } = t, id = job.id, comp = project.comps.find((c) => c.id === t.compId)!;
  const [W, H] = compSize(project, comp, t.long);
  // Exports read the original files at full size, never the proxy. Temporal effects render in order across the
  // workers, reading the frames before through the pool's stage service; the first frame of the range starts cold.
  const depth = historyDepth(comp);
  const ahead = depth ? pool.size + 1 : pool.size + 1;
  const feeds = new FeedSet(false, 24, depth + 1);
  // The soundtrack: the comp's audio tracks mixed (default), the first video's own sound, or none.
  const audioSrc = comp.tracks
    .flatMap((tr) => tr.clips.filter((c) => t.range.in >= c.start && t.range.in < c.start + c.length).map((c) => ({ c, tr })))
    .flatMap(({ c }) => c.sources.map((s) => ({ s, c })))
    .map(({ s, c }) => ('media' in s ? { m: project.media.find((x) => x.id === s.media), s, c } : null))
    .find((x) => x?.m?.video?.hasAudio && x.m.path);
  const opts: EncodeOptions = {
    out: t.out, format: t.format, width: W, height: H, fps: comp.fps, frames: job.frames,
    ...(t.audio === 'tracks' && comp.audio.some((a) => a.clips.length)
      ? { audio: mixdown(project, comp, t.range) }
      : t.audio !== 'none' && audioSrc
        ? { audio: videoSound(audioSrc.m!, audioSrc.s, audioSrc.c, t.range, comp.fps) }
        : {}),
  };
  update(id, { state: 'running', startedAt: Date.now() });
  try {
    await window.moshpit.exportStart(id, opts);
    // Render ahead across the workers, and write strictly in order.
    const inflight = new Map<number, Promise<ArrayBuffer>>();
    const st = exportStats;
    Object.assign(st, { frames: 0, buildMs: 0, renderMs: 0, workMs: 0, waitMs: 0, writeMs: 0, wallMs: 0 });
    const w0 = performance.now();
    const want = (f: number) => {
      if (f < t.range.out && !inflight.has(f)) {
        const t0 = performance.now();
        let t1 = 0;
        inflight.set(
          f,
          buildRequest(project, comp.id, f, t.long, false, (n) => feeds.get(n), depth && f !== t.range.in ? 1 : undefined)
            .then((built) => {
              const r = t.onlyTrack ? { ...built, onlyTrack: t.onlyTrack } : built;
              t1 = performance.now();
              st.buildMs += t1 - t0;
              if (!depth) return pool.render(r, 'batch', f);
              // Pre-render the chain up to the temporal step on any worker; render the frame in full on worker 0.
              if (pool.size > 1) pool.render({ ...r, prerender: true, videos: Object.fromEntries(Object.entries(r.videos).map(([k, v]) => [k, { ...v, data: v.data.slice(0) }])) }, 'batch', f, 1 + (f % (pool.size - 1))).catch(() => undefined);
              return pool.render(r, 'batch', f, 0);
            })
            .then((o) => {
              st.renderMs += performance.now() - t1;
              st.workMs += o.ms;
              return o.data;
            }),
        );
      }
    };
    for (let f = t.range.in; f < t.range.out; f++) {
      if (t.cancelled) throw new Error('cancelled');
      for (let a = f; a < f + ahead; a++) want(a);
      const tw = performance.now();
      const data = await inflight.get(f)!;
      inflight.delete(f);
      st.waitMs += performance.now() - tw;
      const tx = performance.now();
      await window.moshpit.exportFrame(id, new Uint8Array(data));
      st.writeMs += performance.now() - tx;
      st.frames++;
      st.wallMs = performance.now() - w0;
      const done = f - t.range.in + 1;
      if (done % 4 === 0 || done === job.frames) update(id, { done });
    }
    await window.moshpit.exportEnd(id);
    await t.then?.();
    update(id, { state: 'done', done: job.frames });
    setStatus(`${t.verb ?? (job.format === 'resample' ? 'Resampled' : 'Exported')} ${job.name}`);
    t.settle?.();
  } catch (e) {
    await window.moshpit.exportCancel(id).catch(() => {});
    const cancelled = t.cancelled;
    update(id, { state: cancelled ? 'cancelled' : 'failed', message: cancelled ? undefined : errMsg(e) });
    if (!cancelled) setStatus(`${job.name} failed`, 'err');
    t.settle?.(e instanceof Error ? e : new Error(String(e)));
  } finally {
    feeds.close();
  }
}

/** Where an export's time goes (debug hook): per-frame sums over the last export. */
export const exportStats = { frames: 0, buildMs: 0, renderMs: 0, workMs: 0, waitMs: 0, writeMs: 0, wallMs: 0 };
(globalThis as unknown as { __moshpitExport?: () => unknown }).__moshpitExport = () => ({ ...exportStats });
