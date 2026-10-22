import { describe, expect, it, vi } from 'vitest';
import { createAppStore, docActions, isDirty } from '../src/renderer/store';
import type { MediaRef } from '../src/shared/project';

const setup = () => {
  const store = createAppStore();
  return { store, a: docActions(store), s: () => store.getState() };
};
const ref = (id: string, origin: MediaRef['origin'] = 'file'): MediaRef => ({
  id,
  name: id,
  hash: id,
  width: 1,
  height: 1,
  origin,
});

describe('undo / redo', () => {
  it('undoes and redoes every kind of edit', () => {
    const { a, s } = setup();
    const start = s().doc;
    const edits: (() => void)[] = [
      () => a.setSeed(5),
      () => a.setLongSide(512),
      () => a.setAspect('1:1'),
      () => a.setBackground('black'),
      () => a.setParam('base', 'mode', 'blocks'),
      () => a.addEffect('rgb'),
      () => a.toggleEffect(s().doc.still.clip.chain[0].id),
      () => a.moveEffect(s().doc.still.clip.chain[0].id, 1),
      () => a.duplicateEffect(s().doc.still.clip.chain[0].id),
      () => a.removeEffect(s().doc.still.clip.chain[2].id),
      () => a.applyRecipe('Landmark mesh'),
      () => a.addSources([ref('x')]),
      () => a.moveSource(0, 1),
      () => a.removeSource(0),
      () => a.resample(ref('r', 'resample'), 'first'),
      () => a.importPreset({ app: 'moshpit', v: 1, seed: 7, stack: [{ type: 'noise' }] }),
      () => a.setSeedMode(s().doc.still.clip.chain[0].id, { kind: 'everyFrame' }),
      () => a.setTiming({ frames: 48 }),
      () => a.addSources([{ ...ref('v'), video: { fps: 25, duration: 2, frames: 50, hasAudio: false } }]),
      () => a.setSourceIn('v', 0.5),
    ];
    const states = [start];
    for (const e of edits) {
      e();
      a.endGesture();
      states.push(s().doc);
    }
    expect(new Set(states).size).toBe(states.length);
    for (let i = states.length - 2; i >= 0; i--) {
      expect(a.undo()).toBe(true);
      expect(s().doc).toBe(states[i]);
    }
    expect(a.undo()).toBe(false);
    for (let i = 1; i < states.length; i++) {
      expect(a.redo()).toBe(true);
      expect(s().doc).toBe(states[i]);
    }
    expect(a.redo()).toBe(false);
  });

  it('merges one slider drag into a single step', () => {
    const { a, s } = setup();
    const id = s().doc.still.clip.chain[0].id;
    for (const v of [1, 2, 3, 4]) a.setParam(id, 'size', v);
    a.endGesture();
    a.setParam(id, 'size', 9);
    expect(s().past).toHaveLength(2);
    a.undo();
    expect(s().doc.still.clip.chain[0].params.size).toBe(4);
  });

  it('starts a new step after the coalesce window', () => {
    vi.useFakeTimers();
    try {
      const { a, s } = setup();
      a.setParam('base', 'count', 3);
      vi.advanceTimersByTime(5000);
      a.setParam('base', 'count', 4);
      expect(s().past).toHaveLength(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it('a new edit clears redo, and loading clears history', () => {
    const { a, s } = setup();
    a.setSeed(1);
    a.setSeed(2);
    a.undo();
    a.setSeed(3);
    expect(s().future).toHaveLength(0);
    a.load(s().doc, 'p.mosh');
    expect(s().past).toHaveLength(0);
    expect(isDirty(s())).toBe(false);
  });
});

describe('document edits', () => {
  it('first real images replace the samples; resample keeps them', () => {
    const { a, s, store } = setup();
    store.setState({ doc: { ...s().doc, sources: [ref('s1', 'sample'), ref('s2', 'sample')] } });
    a.resample(ref('r', 'resample'), 'add');
    expect(s().doc.sources.map((x) => x.id)).toEqual(['s1', 's2', 'r']);
    a.undo();
    a.addSources([ref('f')]);
    expect(s().doc.sources.map((x) => x.id)).toEqual(['f']);
  });

  it('resample modes match the prototype', () => {
    const { a, s, store } = setup();
    const base = { ...s().doc, sources: [ref('a'), ref('b')] };
    store.setState({ doc: base });
    a.resample(ref('r'), 'replace');
    expect(s().doc.sources.map((x) => x.id)).toEqual(['r']);
    store.setState({ doc: base });
    a.resample(ref('r'), 'first');
    expect(s().doc.sources.map((x) => x.id)).toEqual(['r', 'b']);
  });

  it('new and duplicated instances get unique ids; dirty tracks saves', () => {
    const { a, s } = setup();
    a.addEffect('rgb');
    a.duplicateEffect(s().doc.still.clip.chain.at(-1)!.id);
    const ids = s().doc.still.clip.chain.map((f) => f.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(isDirty(s())).toBe(true);
    a.markSaved('x.mosh');
    expect(isDirty(s())).toBe(false);
  });
});

describe('video', () => {
  it('the first video sets the comp timing; later edits keep it', () => {
    const { a, s } = setup();
    expect(s().doc.timing.frames).toBe(1);
    a.addSources([{ ...ref('v'), video: { fps: 25, duration: 2, frames: 50, hasAudio: true } }]);
    expect(s().doc.timing).toEqual({ fps: 25, frames: 50 });
    a.setTiming({ fps: 30 });
    a.addSources([ref('img')]);
    expect(s().doc.timing).toEqual({ fps: 30, frames: 50 });
  });
});
