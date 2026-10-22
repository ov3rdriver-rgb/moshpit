// App state. Every change to the document goes through `edit`, which records undo history.
import { applyRecipe, defaultStill, importPresetV1, makeInstance, RECIPES, type SeedMode } from '@moshpit/engine';
import { createStore, useStore } from 'zustand';
import { STILL_TIMING, type Doc, type MediaRef, type Timing } from '../shared/project';

export type ResampleMode = 'add' | 'replace' | 'first';
export type StatusKind = '' | 'busy' | 'err';
/** Param scope: 'base' for the base mix, otherwise an effect instance id. */
export type Scope = string;

const HISTORY_LIMIT = 200;
/** Edits with the same key this close together (one slider drag, one text field) merge into one undo step. */
const COALESCE_MS = 1500;

export interface AppState {
  doc: Doc;
  past: Doc[];
  future: Doc[];
  /** The doc as last saved or opened; dirty when `doc` differs. */
  saved: Doc;
  projectPath: string | null;
  lastKey: string | null;
  lastAt: number;

  // UI state, not part of undo.
  open: Record<string, boolean>;
  resampleMode: ResampleMode;
  /** Export long side: 0 means the project's long side. */
  exportSize: number;
  status: { text: string; kind: StatusKind };
  notes: Record<string, string>;
  dims: string;
  picking: { scope: Scope; key: string } | null;
  variations: boolean;
  /** Playhead, in comp frames. */
  frame: number;
  playing: boolean;
  /** Loop region in frames (inclusive start, exclusive end); null loops the whole comp. */
  loop: { in: number; out: number } | null;
  /** Preview resolution divisor: 1, 2 or 4. */
  proxy: number;
  /** Frames skipped during playback since play started. */
  dropped: number;
  exportFormat: ExportFormatId;
  jobs: ExportJob[];
  /** Filmstrip image URL per video hash. */
  strips: Record<string, string>;
  /** Proxy progress per video hash, 0-1. */
  proxyProgress: Record<string, number>;
}

export type ExportFormatId = 'png' | 'png-seq' | 'prores4444' | 'h264' | 'vp9' | 'gif';

export interface ExportJob {
  id: number;
  name: string;
  format: ExportFormatId;
  frames: number;
  done: number;
  state: 'queued' | 'running' | 'done' | 'failed' | 'cancelled';
  message?: string;
  startedAt?: number;
}

export const initialDoc = (): Doc => {
  const still = applyRecipe(defaultStill(), 'Classic mosh');
  return { still, sources: [], timing: { ...STILL_TIMING } };
};

const fresh = (
  doc: Doc,
): Pick<AppState, 'doc' | 'past' | 'future' | 'saved' | 'lastKey' | 'lastAt' | 'notes'> => ({
  doc,
  past: [],
  future: [],
  saved: doc,
  lastKey: null,
  lastAt: 0,
  notes: {},
});

export const createAppStore = (doc = initialDoc()) =>
  createStore<AppState>(() => ({
    ...fresh(doc),
    projectPath: null,
    open: Object.fromEntries(doc.still.clip.chain.slice(1, 2).map((f) => [f.id, true])),
    resampleMode: 'add',
    exportSize: 0,
    status: { text: 'Ready', kind: '' },
    dims: '',
    picking: null,
    variations: false,
    frame: 0,
    playing: false,
    loop: null,
    proxy: 2,
    dropped: 0,
    exportFormat: 'png',
    jobs: [],
    strips: {},
    proxyProgress: {},
  }));

export type AppStore = ReturnType<typeof createAppStore>;

/** Document edits and history over a store. Pure state logic: no workers, no IPC. */
export function docActions(store: AppStore) {
  const get = store.getState,
    set = store.setState;

  function edit(fn: (d: Doc) => void, key: string | null = null) {
    const s = get(),
      now = Date.now();
    const next = structuredClone(s.doc);
    fn(next);
    const merge = key !== null && key === s.lastKey && now - s.lastAt < COALESCE_MS;
    set({
      doc: next,
      past: merge ? s.past : [...s.past, s.doc].slice(-HISTORY_LIMIT),
      future: [],
      lastKey: key,
      lastAt: now,
    });
  }

  const chain = (d: Doc) => d.still.clip.chain;
  const indexOf = (d: Doc, id: string) => chain(d).findIndex((f) => f.id === id);

  return {
    edit,
    /** Ends a gesture so the next edit with the same key starts a new undo step. */
    endGesture: () => set({ lastKey: null }),
    undo() {
      const s = get();
      if (!s.past.length) return false;
      set({
        doc: s.past[s.past.length - 1],
        past: s.past.slice(0, -1),
        future: [s.doc, ...s.future],
        lastKey: null,
      });
      return true;
    },
    redo() {
      const s = get();
      if (!s.future.length) return false;
      set({ doc: s.future[0], future: s.future.slice(1), past: [...s.past, s.doc], lastKey: null });
      return true;
    },
    /** Replace the whole document (new / open), clearing history. */
    load(doc: Doc, projectPath: string | null) {
      set({ ...fresh(doc), projectPath, open: {}, picking: null, frame: 0, playing: false, loop: null });
    },
    markSaved(projectPath: string) {
      set({ saved: get().doc, projectPath });
    },

    setParam(scope: Scope, key: string, value: unknown) {
      edit((d) => {
        if (scope === 'base') (d.still.clip.base as Record<string, unknown>)[key] = value;
        else {
          const f = chain(d).find((x) => x.id === scope);
          if (f) f.params[key] = value;
        }
      }, `param:${scope}:${key}`);
    },
    setSeed: (seed: number) =>
      edit((d) => {
        d.still.seed = seed;
      }),
    setLongSide: (n: number) =>
      edit((d) => {
        d.still.longSide = n;
      }),
    setAspect: (a: string) =>
      edit((d) => {
        d.still.aspect = a;
      }),
    setBackground: (bg: string) =>
      edit((d) => {
        d.still.background = bg;
      }),

    addEffect(type: string) {
      const fx = makeInstance(type);
      edit((d) => {
        chain(d).push(fx);
      });
      set({ open: { ...get().open, [fx.id]: true } });
    },
    toggleEffect: (id: string) =>
      edit((d) => {
        const f = chain(d)[indexOf(d, id)];
        if (f) f.on = !f.on;
      }),
    moveEffect: (id: string, delta: number) =>
      edit((d) => {
        const c = chain(d),
          i = indexOf(d, id),
          j = i + delta;
        if (i < 0 || j < 0 || j >= c.length) return;
        [c[i], c[j]] = [c[j], c[i]];
      }),
    duplicateEffect(id: string) {
      const src = get().doc.still.clip.chain.find((f) => f.id === id);
      if (!src) return;
      const copy = makeInstance(src.type, structuredClone(src.params));
      copy.on = src.on;
      edit((d) => {
        chain(d).splice(indexOf(d, id) + 1, 0, copy);
      });
      set({ open: { ...get().open, [copy.id]: true } });
    },
    removeEffect: (id: string) =>
      edit((d) => {
        chain(d).splice(indexOf(d, id), 1);
      }),
    toggleOpen: (id: string) => set({ open: { ...get().open, [id]: !get().open[id] } }),

    applyRecipe(name: string) {
      const r = RECIPES[name];
      if (!r) return;
      let opened: string | undefined;
      edit((d) => {
        d.still = applyRecipe(d.still, name);
        opened = d.still.clip.chain[RECIPE_OPEN[name] ?? 0]?.id;
      });
      set({ open: opened ? { [opened]: true } : {} });
    },
    /** Import a v1 preset JSON: replaces seed, size, aspect, background, base and chain; keeps sources. */
    importPreset(json: unknown) {
      const still = importPresetV1(json);
      edit((d) => {
        d.still = still;
      });
      set({ open: {} });
    },

    setSeedMode: (id: string, mode: SeedMode) =>
      edit((d) => {
        const f = chain(d)[indexOf(d, id)];
        if (f) f.seedMode = mode;
      }, `seed:${id}`),
    setTiming: (t: Partial<Timing>) =>
      edit((d) => {
        d.timing = { ...d.timing, ...t };
      }, 'timing'),
    setSourceIn: (id: string, seconds: number) =>
      edit((d) => {
        const s = d.sources.find((x) => x.id === id);
        if (s) s.in = Math.max(0, seconds);
      }, `in:${id}`),

    addSources: (refs: MediaRef[]) =>
      edit((d) => {
        // The generated samples give way to the first real images, as in the prototype.
        if (d.sources.every((s) => s.origin === 'sample')) d.sources = [];
        d.sources.push(...refs);
        // The first video sets the comp's rate and length (a still comp is one frame).
        const v = refs.find((r) => r.video);
        if (v?.video && d.timing.frames <= 1) d.timing = { fps: v.video.fps, frames: v.video.frames };
      }),
    removeSource: (i: number) =>
      edit((d) => {
        d.sources.splice(i, 1);
      }),
    moveSource: (i: number, delta: number) =>
      edit((d) => {
        const j = i + delta;
        if (j < 0 || j >= d.sources.length) return;
        [d.sources[i], d.sources[j]] = [d.sources[j], d.sources[i]];
      }),
    relinkSource: (id: string, ref: MediaRef) =>
      edit((d) => {
        d.sources = d.sources.map((s) => (s.id === id ? { ...ref, id } : s));
      }),
    resample(ref: MediaRef, mode: ResampleMode) {
      edit((d) => {
        if (mode === 'replace' || !d.sources.length) d.sources = [ref];
        else if (mode === 'first') d.sources[0] = ref;
        else d.sources.push(ref);
      });
    },
  };
}

/** Which chain card each recipe opens, matching the prototype. */
const RECIPE_OPEN: Record<string, number> = {
  'Mosaic drip portrait': 1,
  'Body-part collage': 1,
  'Landmark mesh': 2,
  'Blob tracker': 2,
  'Colour blob tracker': 0,
  'Classic mosh': 1,
};

export type DocActions = ReturnType<typeof docActions>;

export const isDirty = (s: AppState) => s.doc !== s.saved;

export const store = createAppStore();
export const actions = docActions(store);
export const useApp = <T>(sel: (s: AppState) => T) => useStore(store, sel);
