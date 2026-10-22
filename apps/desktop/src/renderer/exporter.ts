// Background export queue: renders the comp frame by frame in the pool and streams frames to an ffmpeg encoder in main.
import { FORMATS, type EncodeOptions, type ExportFormat } from '@moshpit/media/types';
import { basename, dirname } from '../shared/paths';
import type { Doc, MediaRef } from '../shared/project';
import { buildRequest, compSize, exportPng, MAX_EXPORT, pool, setStatus, type VideoGetter } from './controller';
import { store, type ExportFormatId, type ExportJob } from './store';
import { VideoFeed } from './video';

export const EXPORT_FORMATS: { id: ExportFormatId; label: string }[] = [
  { id: 'png', label: 'PNG (this frame)' },
  ...(Object.entries(FORMATS) as [ExportFormat, (typeof FORMATS)[ExportFormat]][]).map(([id, f]) => ({ id, label: f.label })),
];

interface Task {
  job: ExportJob;
  doc: Doc;
  long: number;
  range: { in: number; out: number };
  out: string;
  cancelled: boolean;
}

let nextId = 1;
const tasks: Task[] = [];
let running = false;

function update(id: number, patch: Partial<ExportJob>) {
  store.setState((s) => ({ jobs: s.jobs.map((j) => (j.id === id ? { ...j, ...patch } : j)) }));
}

/** Queue an export of the current comp (loop region if set) in the chosen format. */
export async function queueExport() {
  const s = store.getState(), format = s.exportFormat;
  if (format === 'png') return exportPng();
  if (!s.doc.sources.length) return setStatus('Add some media first.', 'err');
  const n = s.doc.timing.frames;
  const range = s.loop && s.loop.out > s.loop.in ? { ...s.loop } : { in: 0, out: n };
  const f = FORMATS[format];
  const picked = await window.moshpit.pickExportPath(`moshpit-${s.doc.still.seed}.${f.ext}`, f.ext);
  if (!picked) return setStatus('Export cancelled');
  // A PNG sequence goes next to the chosen name as name_00000.png, name_00001.png, …
  const out = format === 'png-seq' ? `${dirname(picked)}/${basename(picked).replace(/\.png$/i, '')}_%05d.png` : picked;
  const job: ExportJob = { id: nextId++, name: basename(picked), format, frames: range.out - range.in, done: 0, state: 'queued' };
  tasks.push({ job, doc: s.doc, long: Math.min(MAX_EXPORT, s.exportSize || s.doc.still.longSide), range, out, cancelled: false });
  store.setState((st) => ({ jobs: [...st.jobs, job] }));
  void pump();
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
      const t = tasks[0];
      await run(t);
      tasks.shift();
    }
  } finally {
    running = false;
  }
}

async function run(t: Task) {
  const { job, doc } = t, id = job.id, fps = doc.timing.fps;
  const [W, H] = compSize(doc, t.long);
  const feeds = new Map<string, VideoFeed>();
  // Exports read the original files at full size, never the proxy.
  const getVideo: VideoGetter = (ref: MediaRef, frame, w, h) => {
    let f = feeds.get(ref.id);
    if (!f) feeds.set(ref.id, (f = new VideoFeed(ref, w, h, fps, false, 24)));
    return f.get(frame);
  };
  const audioSrc = doc.sources.find((m) => m.video?.hasAudio && m.path);
  const opts: EncodeOptions = {
    out: t.out, format: job.format as ExportFormat, width: W, height: H, fps, frames: job.frames,
    ...(audioSrc ? { audio: { path: audioSrc.path!, start: (audioSrc.in ?? 0) + t.range.in / fps } } : {}),
  };
  update(id, { state: 'running', startedAt: Date.now() });
  try {
    await window.moshpit.exportStart(id, opts);
    // Render up to one frame per worker ahead, and write strictly in order.
    const inflight = new Map<number, Promise<ArrayBuffer>>();
    const want = (f: number) => {
      if (f < t.range.out && !inflight.has(f))
        inflight.set(f, buildRequest(doc, t.long, f, false, getVideo).then((r) => pool.render(r, 'batch')).then((o) => o.data));
    };
    for (let f = t.range.in; f < t.range.out; f++) {
      if (t.cancelled) throw new Error('cancelled');
      for (let a = f; a < f + pool.size + 1; a++) want(a);
      const data = await inflight.get(f)!;
      inflight.delete(f);
      await window.moshpit.exportFrame(id, new Uint8Array(data));
      const done = f - t.range.in + 1;
      if (done % 4 === 0 || done === job.frames) update(id, { done });
    }
    await window.moshpit.exportEnd(id);
    update(id, { state: 'done', done: job.frames });
    setStatus(`Exported ${job.name}`);
  } catch (e) {
    await window.moshpit.exportCancel(id).catch(() => {});
    const cancelled = t.cancelled;
    update(id, { state: cancelled ? 'cancelled' : 'failed', message: cancelled ? undefined : e instanceof Error ? e.message : String(e) });
    if (!cancelled) setStatus(`Export of ${job.name} failed`, 'err');
  } finally {
    for (const f of feeds.values()) f.close();
  }
}
