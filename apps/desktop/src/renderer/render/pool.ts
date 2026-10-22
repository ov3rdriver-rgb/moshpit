// A pool of engine workers. The UI thread only queues jobs and draws results.
import type { FromWorker, RenderOutput, RenderRequest, ToWorker } from './protocol';

export class StaleRender extends Error {
  constructor() {
    super('Superseded by a newer render.');
  }
}

/** 'preview' keeps only the newest pending job; 'batch' (variations, export, resample) queues everything. */
export type Lane = 'preview' | 'batch';

interface Job {
  id: number;
  req: RenderRequest;
  lane: Lane;
  resolve(o: RenderOutput): void;
  reject(e: Error): void;
}

interface Slot {
  worker: Worker;
  job: Job | null;
  media: Set<string>;
}

export type WorkerFactory = () => Worker;

export const defaultWorkerFactory: WorkerFactory = () =>
  new Worker(new URL('./worker.ts', import.meta.url), { type: 'module', name: 'moshpit-engine' });

/** Cores − 1, capped so decoded source caches don't multiply memory too far. */
export const defaultPoolSize = () => Math.max(1, Math.min(6, (navigator.hardwareConcurrency || 4) - 1));

export class RenderPool {
  private slots: Slot[];
  private queue: Job[] = [];
  private media = new Map<string, Uint8Array>();
  private nextId = 1;

  constructor(size = defaultPoolSize(), factory: WorkerFactory = defaultWorkerFactory) {
    this.slots = Array.from({ length: size }, () => {
      const slot: Slot = { worker: factory(), job: null, media: new Set() };
      slot.worker.onmessage = (e: MessageEvent<FromWorker>) => this.finish(slot, e.data);
      slot.worker.onerror = (e) => this.fail(slot, new Error(e.message || 'Render worker crashed.'));
      return slot;
    });
  }

  get size() {
    return this.slots.length;
  }

  /** Register encoded media. Workers receive it the first time a job needs it. */
  addMedia(hash: string, bytes: Uint8Array) {
    this.media.set(hash, bytes);
  }

  hasMedia(hash: string) {
    return this.media.has(hash);
  }

  render(req: RenderRequest, lane: Lane = 'batch'): Promise<RenderOutput> {
    return new Promise((resolve, reject) => {
      if (lane === 'preview') {
        for (const j of this.queue.filter((q) => q.lane === 'preview')) j.reject(new StaleRender());
        this.queue = this.queue.filter((q) => q.lane !== 'preview');
        // Previews jump the queue so editing stays responsive during long exports.
        this.queue.unshift({ id: this.nextId++, req, lane, resolve, reject });
      } else this.queue.push({ id: this.nextId++, req, lane, resolve, reject });
      this.pump();
    });
  }

  dispose() {
    for (const s of this.slots) s.worker.terminate();
    for (const j of this.queue) j.reject(new StaleRender());
    this.queue = [];
  }

  private pump() {
    for (const slot of this.slots) {
      if (slot.job || !this.queue.length) continue;
      const job = this.queue.shift()!;
      const missing = job.req.sources.filter((h) => !slot.media.has(h));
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
      slot.job = job;
      slot.worker.postMessage({ t: 'render', id: job.id, req: job.req } satisfies ToWorker);
    }
  }

  private finish(slot: Slot, m: FromWorker) {
    const job = slot.job;
    slot.job = null;
    if (job && job.id === m.id) {
      if (m.t === 'done')
        job.resolve({ width: m.width, height: m.height, data: m.data, notes: m.notes, ms: m.ms });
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
