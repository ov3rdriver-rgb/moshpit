// A pool of engine workers. The UI thread only queues jobs and draws results.
import type { FeatureData } from '@moshpit/engine';
import type { FromWorker, RenderOutput, RenderRequest, ToWorker, Seed } from './protocol';

export class StaleRender extends Error {
  constructor() {
    super('Superseded by a newer render.');
  }
}

/**
 * Queue priority, highest first. 'preview' keeps only the newest pending job; 'play' (playback frames)
 * and 'batch' (variations, export, resample) queue everything.
 */
export type Lane = 'preview' | 'play' | 'batch';
const PRIORITY: Record<Lane, number> = { preview: 0, play: 1, batch: 2 };

interface Job {
  id: number;
  req: RenderRequest;
  lane: Lane;
  /** Caller's label for the job (playback uses the frame number), for `cancel`. */
  tag?: number;
  /** Run only on worker `affinity % size`, so its stage cache sees neighbouring frames. */
  affinity?: number;
  resolve(o: RenderOutput): void;
  reject(e: Error): void;
}

interface Slot {
  worker: Worker;
  job: Job | null;
  media: Set<string>;
  analyses: Set<string>;
  /** Shared stage keys this worker's cache holds (rendered there, or seeded). */
  has: Set<string>;
}

/** Shared stages kept for seeding, least recent first, within SHARED_BUDGET bytes. */
const SHARED_BUDGET = 256 * 1024 ** 2;

export type WorkerFactory = () => Worker;

export const defaultWorkerFactory: WorkerFactory = () =>
  new Worker(new URL('./worker.ts', import.meta.url), { type: 'module', name: 'moshpit-engine' });

/** The stage cache's memory budget across all workers (ARCHITECTURE.md: 2 GB by default). */
export const CACHE_BUDGET = 2 * 1024 ** 3;

/**
 * Cores − 1, capped at 4. Measured on a 6P + 8E hybrid laptop: 4 workers rendered a heavy comp at 12 fps, 6 at
 * 9.5 (the extra workers landed on efficiency cores and every frame took twice as long). MOSHPIT_WORKERS or the
 * transport bar's setting override it.
 */
export const defaultPoolSize = () => (globalThis as { moshpit?: { workers?: number } }).moshpit?.workers || Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 4) - 1));

export class RenderPool {
  private slots: Slot[];
  private queue: Job[] = [];
  private media = new Map<string, Uint8Array>();
  private analyses = new Map<string, FeatureData>();
  private nextId = 1;

  private factory: WorkerFactory;

  constructor(size = defaultPoolSize(), factory: WorkerFactory = defaultWorkerFactory) {
    this.factory = factory;
    this.slots = this.makeSlots(size);
  }

  private makeSlots(size: number) {
    return Array.from({ length: size }, () => {
      const slot: Slot = { worker: this.factory(), job: null, media: new Set(), analyses: new Set(), has: new Set() };
      slot.worker.onmessage = (e: MessageEvent<FromWorker>) => this.finish(slot, e.data);
      slot.worker.onerror = (e) => this.fail(slot, new Error(e.message || 'Render worker crashed.'));
      slot.worker.postMessage({ t: 'config', cacheBytes: Math.floor(CACHE_BUDGET / size) } satisfies ToWorker);
      return slot;
    });
  }

  /** Change the number of workers: running jobs fail as stale, caches start empty, media is re-sent as needed. */
  resize(size: number) {
    size = Math.max(1, Math.min(16, Math.round(size)));
    if (size === this.slots.length) return;
    for (const s of this.slots) {
      s.job?.reject(new StaleRender());
      s.worker.terminate();
    }
    for (const w of this.waiters) this.answer(w.slot, w.id, null);
    this.waiters = [];
    this.slots = this.makeSlots(size);
    this.pump();
  }

  private shared = new Map<string, Seed>();
  private sharedBytes = 0;
  /** Workers waiting for a stage another frame is producing (frame `tag`), answered on share or when no earlier frame remains. */
  private waiters: { slot: Slot; id: number; key: string; tag: number | undefined }[] = [];

  /** A worker lacks a stage: hand it over now, or once an earlier frame shares it; null when none can. */
  private need(slot: Slot, id: number, key: string) {
    const have = this.shared.get(key);
    if (have) return this.answer(slot, id, have);
    this.waiters.push({ slot, id, key, tag: slot.job?.tag });
    this.settleWaiters();
  }

  private answer(slot: Slot, id: number, seed: Seed | null) {
    if (seed) {
      const data = seed.data.slice(0);
      slot.has.add(seed.key);
      slot.worker.postMessage({ t: 'stage', id, seed: { ...seed, data } } satisfies ToWorker, [data]);
    } else slot.worker.postMessage({ t: 'stage', id, seed: null } satisfies ToWorker);
  }

  /** Answer waiters whose stage arrived, and those no earlier frame (queued or rendering) can still produce. */
  private settleWaiters() {
    if (!this.waiters.length) return;
    // Earlier: a queued or running job of an earlier frame, or of the same frame on another worker (a pre-render).
    const earlier = (w: { slot: Slot; tag: number | undefined }) =>
      w.tag !== undefined &&
      (this.queue.some((q) => q.tag !== undefined && q.tag <= w.tag!) || this.slots.some((s) => s !== w.slot && s.job && s.job.tag !== undefined && s.job.tag <= w.tag!));
    this.waiters = this.waiters.filter((w) => {
      const have = this.shared.get(w.key);
      if (have) this.answer(w.slot, w.id, have);
      else if (!earlier(w)) this.answer(w.slot, w.id, null);
      else return true;
      return false;
    });
  }

  /** Keep stages a worker shared (newest last), dropping the oldest past the budget. */
  private remember(slot: Slot, seeds: Seed[]) {
    for (const s of seeds) {
      const old = this.shared.get(s.key);
      if (old) {
        this.sharedBytes -= old.data.byteLength;
        this.shared.delete(s.key);
      }
      this.shared.set(s.key, s);
      this.sharedBytes += s.data.byteLength;
      slot.has.add(s.key);
    }
    this.settleWaiters();
    while (this.sharedBytes > SHARED_BUDGET && this.shared.size) {
      const [k, v] = this.shared.entries().next().value!;
      this.shared.delete(k);
      this.sharedBytes -= v.data.byteLength;
      for (const sl of this.slots) sl.has.delete(k);
    }
  }

  get size() {
    return this.slots.length;
  }

  /** Register audio analysis for automation. Workers receive it the first time a job needs it. */
  addAnalysis(hash: string, data: FeatureData) {
    this.analyses.set(hash, data);
  }

  /** Register encoded media. Workers receive it the first time a job needs it. */
  addMedia(hash: string, bytes: Uint8Array) {
    this.media.set(hash, bytes);
  }

  hasAnalysis(hash: string) {
    return this.analyses.has(hash);
  }

  hasMedia(hash: string) {
    return this.media.has(hash);
  }

  render(req: RenderRequest, lane: Lane = 'batch', tag?: number, affinity?: number): Promise<RenderOutput> {
    return new Promise((resolve, reject) => {
      if (lane === 'preview') {
        for (const j of this.queue.filter((q) => q.lane === 'preview')) j.reject(new StaleRender());
        this.queue = this.queue.filter((q) => q.lane !== 'preview');
      }
      // Previews and playback jump ahead of batch jobs, so editing stays responsive during long exports.
      const job = { id: this.nextId++, req, lane, tag, affinity, resolve, reject };
      const at = this.queue.findIndex((q) => PRIORITY[q.lane] > PRIORITY[lane]);
      if (at < 0) this.queue.push(job);
      else this.queue.splice(at, 0, job);
      this.pump();
    });
  }

  /**
   * Drop queued (not yet started) jobs of a lane, optionally only those whose tag matches; they reject with
   * StaleRender. Playback uses it so late frames and old plays never back up the queue.
   */
  cancel(lane: Lane, which: (tag: number | undefined) => boolean = () => true) {
    const drop = this.queue.filter((q) => q.lane === lane && which(q.tag));
    if (!drop.length) return 0;
    this.queue = this.queue.filter((q) => !drop.includes(q));
    for (const j of drop) j.reject(new StaleRender());
    this.settleWaiters();
    return drop.length;
  }

  /** Jobs waiting for a worker. */
  get queued() {
    return this.queue.length;
  }

  dispose() {
    for (const s of this.slots) s.worker.terminate();
    for (const j of this.queue) j.reject(new StaleRender());
    this.queue = [];
  }

  private pump() {
    for (const [i, slot] of this.slots.entries()) {
      if (slot.job || !this.queue.length) continue;
      // The first job this worker may take: any without affinity, or one pinned to it.
      const at = this.queue.findIndex((q) => q.affinity === undefined || q.affinity % this.slots.length === i);
      if (at < 0) continue;
      const job = this.queue.splice(at, 1)[0];
      const missing = job.req.images.filter((h) => !slot.media.has(h));
      for (const h of missing) {
        const bytes = this.media.get(h);
        if (!bytes) {
          job.reject(new Error(`Media ${h.slice(0, 8)} is not loaded.`));
          this.pump();
          return;
        }
        const copy = bytes.slice().buffer as ArrayBuffer;
        slot.worker.postMessage({ t: 'media', hash: h, bytes: copy } satisfies ToWorker, [copy]);
        slot.media.add(h);
      }
      for (const h of job.req.analyses) {
        const data = this.analyses.get(h);
        if (!data || slot.analyses.has(h)) continue;
        slot.worker.postMessage({ t: 'analysis', hash: h, data } satisfies ToWorker);
        slot.analyses.add(h);
      }
      slot.job = job;
      // Raw frames are transferred, not copied: the caller hands them over.
      const transfer = Object.values(job.req.videos).map((v) => v.data);
      slot.worker.postMessage({ t: 'render', id: job.id, req: job.req } satisfies ToWorker, transfer);
    }
  }

  private finish(slot: Slot, m: FromWorker) {
    if (m.t === 'share') return this.remember(slot, [m.seed]);
    if (m.t === 'need') return this.need(slot, m.id, m.key);
    const job = slot.job;
    slot.job = null;
    this.settleWaiters();
    if (job && job.id === m.id) {
      if (m.t === 'done')
        job.resolve({ width: m.width, height: m.height, data: m.data, notes: m.notes, times: m.times, ms: m.ms, cache: m.cache });
      else job.reject(new Error(m.message));
    }
    this.pump();
  }

  private fail(slot: Slot, e: Error) {
    slot.job?.reject(e);
    slot.job = null;
    this.pump();
  }
}
