// A pool of engine workers. The UI thread only queues jobs and draws results.
import type { FeatureData } from '@moshpit/engine';
import type { FromWorker, RenderOutput, RenderRequest, ToWorker } from './protocol';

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
}

export type WorkerFactory = () => Worker;

export const defaultWorkerFactory: WorkerFactory = () =>
  new Worker(new URL('./worker.ts', import.meta.url), { type: 'module', name: 'moshpit-engine' });

/** The stage cache's memory budget across all workers (ARCHITECTURE.md: 2 GB by default). */
export const CACHE_BUDGET = 2 * 1024 ** 3;

/** Cores − 1, capped so decoded source caches don't multiply memory too far. */
export const defaultPoolSize = () => Math.max(1, Math.min(6, (navigator.hardwareConcurrency || 4) - 1));

export class RenderPool {
  private slots: Slot[];
  private queue: Job[] = [];
  private media = new Map<string, Uint8Array>();
  private analyses = new Map<string, FeatureData>();
  private nextId = 1;

  constructor(size = defaultPoolSize(), factory: WorkerFactory = defaultWorkerFactory) {
    this.slots = Array.from({ length: size }, () => {
      const slot: Slot = { worker: factory(), job: null, media: new Set(), analyses: new Set() };
      slot.worker.onmessage = (e: MessageEvent<FromWorker>) => this.finish(slot, e.data);
      slot.worker.onerror = (e) => this.fail(slot, new Error(e.message || 'Render worker crashed.'));
      slot.worker.postMessage({ t: 'config', cacheBytes: Math.floor(CACHE_BUDGET / size) } satisfies ToWorker);
      return slot;
    });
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
    const job = slot.job;
    slot.job = null;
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
