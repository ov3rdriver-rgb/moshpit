import { newProject } from '@moshpit/project';
import { describe, expect, it, vi } from 'vitest';
import { createAppStore, currentClip, isDirty, projectActions } from '../src/renderer/store';

const IMG = { id: 'img', name: 'a.png', hash: 'h', width: 4, height: 3, origin: 'file' as const };
const setup = () => {
  const store = createAppStore(newProject([IMG]));
  return { store, a: projectActions(store), s: () => store.getState() };
};

describe('undo / redo over commands', () => {
  it('every command run is one undoable step', () => {
    const { a, s } = setup();
    const comp = s().project.mainComp, clip = s().clipId!;
    const states = [s().project];
    const steps: [string, Record<string, unknown>][] = [
      ['comp.set', { comp, seed: 5 }],
      ['comp.set', { comp, frames: 90 }],
      ['effect.add', { target: clip, type: 'rgb' }],
      ['track.add', { comp }],
      ['tempo.set', { bpm: 140 }],
      ['marker.add', { frame: 12 }],
      ['clip.split', { clip, frame: 30 }],
    ];
    for (const [n, args] of steps) {
      a.run(n, args);
      states.push(s().project);
    }
    for (let i = states.length - 2; i >= 0; i--) {
      expect(a.undo()).toBe(true);
      expect(s().project).toBe(states[i]);
    }
    expect(a.undo()).toBe(false);
    for (let i = 1; i < states.length; i++) {
      expect(a.redo()).toBe(true);
      expect(s().project).toBe(states[i]);
    }
  });

  it('merges a keyed gesture into one step, and splits after endGesture or the time window', () => {
    vi.useFakeTimers();
    try {
      const { a, s } = setup();
      const fx = currentClip(s())!.chain[0].id;
      for (const v of [1, 2, 3]) a.run('param.set', { effect: fx, key: 'size', value: v }, `param:${fx}:size`);
      expect(s().past).toHaveLength(1);
      a.endGesture();
      a.run('param.set', { effect: fx, key: 'size', value: 4 }, `param:${fx}:size`);
      vi.advanceTimersByTime(5000);
      a.run('param.set', { effect: fx, key: 'size', value: 5 }, `param:${fx}:size`);
      expect(s().past).toHaveLength(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it('a drag runs from its base: passing over a clip leaves it intact, and the drag is one step', () => {
    const { a, s } = setup();
    const comp = s().project.mainComp;
    a.run('comp.set', { comp, frames: 100 });
    const track = s().project.comps[0].tracks[0].id, first = s().clipId!;
    a.run('clip.trim', { clip: first, edge: 'end', frame: 40 });
    const second = a.run<string>('clip.add', { track, start: 60, length: 20 });
    const base = s().project, steps = s().past.length;
    a.runFrom(base, 'clip.move', { clip: second, start: 30 }); // over the first clip: trims it…
    a.runFrom(base, 'clip.move', { clip: second, start: 70 }); // …but moving on restores it
    const clips = s().project.comps[0].tracks[0].clips;
    expect(clips.find((c) => c.id === first)!.length).toBe(40);
    expect(clips.find((c) => c.id === second)!.start).toBe(70);
    expect(s().past).toHaveLength(steps + 1);
    a.undo();
    expect(s().project).toBe(base);
  });

  it('rejected commands change nothing; loading clears history and dirty', () => {
    const { a, s } = setup();
    const before = s().project;
    expect(() => a.run('track.set', { track: 'nope', mute: true })).toThrow();
    expect(s().project).toBe(before);
    a.run('tempo.set', { bpm: 99 });
    expect(isDirty(s())).toBe(true);
    a.load(newProject(), null);
    expect(s().past).toHaveLength(0);
    expect(isDirty(s())).toBe(false);
  });
});
