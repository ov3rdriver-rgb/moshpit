import { applyRecipe, defaultStill } from '@moshpit/engine';
import { describe, expect, it } from 'vitest';
import { basename, dirname, relative, resolve } from '../src/shared/paths';
import {
  fromProject,
  MIGRATIONS,
  migrate,
  PROJECT_VERSION,
  toProject,
  type Doc,
} from '../src/shared/project';

const doc = (): Doc => ({
  timing: { fps: 24, frames: 96 },
  still: applyRecipe({ ...defaultStill(), seed: 99, longSide: 1600, aspect: '4:5' }, 'Classic mosh'),
  sources: [
    {
      id: 'm1',
      name: 'a.png',
      hash: 'aa',
      width: 10,
      height: 20,
      origin: 'file',
      path: 'C:\\art\\in\\a.png',
    },
    {
      id: 'm2',
      name: 'resample-1',
      hash: 'bb',
      width: 30,
      height: 40,
      origin: 'resample',
      path: 'C:\\art\\proj\\p.media\\bb.png',
    },
  ],
});

describe('paths', () => {
  it('relates and resolves Windows paths', () => {
    expect(relative('C:\\art\\proj', 'C:\\art\\in\\a.png')).toBe('../in/a.png');
    expect(resolve('C:\\art\\proj', '../in/a.png')).toBe('C:\\art\\in\\a.png');
    expect(relative('C:\\art', 'D:\\x.png')).toBe('D:/x.png');
  });
  it('relates and resolves POSIX paths', () => {
    expect(relative('/u/me/proj', '/u/me/img/b.jpg')).toBe('../img/b.jpg');
    expect(resolve('/u/me/proj', '../img/b.jpg')).toBe('/u/me/img/b.jpg');
    expect(dirname('/u/me/p.mosh')).toBe('/u/me');
    expect(basename('C:\\a\\p.mosh')).toBe('p.mosh');
  });
});

describe('.mosh project', () => {
  it('round-trips a doc with relative media paths', () => {
    const d = doc(),
      dir = 'C:\\art\\proj';
    const p = toProject(d, (abs) => relative(dir, abs));
    expect(p.version).toBe(PROJECT_VERSION);
    expect(p.media.map((m) => m.path)).toEqual(['../in/a.png', 'p.media/bb.png']);
    const back = fromProject(JSON.stringify(p), (rel) => resolve(dir, rel));
    expect(back).toEqual(d);
  });

  it('keeps legacy seed keys so imported looks survive a save', () => {
    const p = toProject(doc(), (a) => a);
    expect(p.comps[0].tracks[0].clips[0].chain[0].seedKey).toBe('0:face');
  });

  it('fills params added to an effect since the file was saved, and drops unknown effects', () => {
    const p = toProject(doc(), (a) => a);
    const chain = p.comps[0].tracks[0].clips[0].chain;
    delete chain[0].params.action;
    chain.push({ id: 'x', type: 'not-an-effect', on: true, params: {}, seedMode: { kind: 'fixed' } });
    const back = fromProject(JSON.stringify(p), (a) => a);
    expect(back.still.clip.chain).toHaveLength(6);
    expect(back.still.clip.chain[0].params.action).toBeDefined();
  });

  it('round-trips video media, in-points, timing and seed modes', () => {
    const d = doc();
    d.sources.push({
      id: 'v', name: 'clip.mp4', hash: 'qabc', width: 640, height: 360, origin: 'file', path: 'C:\\art\\clip.mp4',
      video: { fps: 30, duration: 3, frames: 90, hasAudio: true }, in: 1.5,
    });
    d.still.clip.chain[0].seedMode = { kind: 'everyN', n: 4 };
    const p = toProject(d, (abs) => relative('C:\\art\\proj', abs));
    expect(p.comps[0]).toMatchObject({ fps: 24, frames: 96 });
    expect(p.comps[0].tracks[0].clips[0].sources.at(-1)).toEqual({ media: 'v', in: 1.5 });
    expect(p.media.at(-1)).not.toHaveProperty('in');
    expect(fromProject(JSON.stringify(p), (rel) => resolve('C:\\art\\proj', rel))).toEqual(d);
  });

  it('opens an M1 (version 1) project as a one-frame still', () => {
    const v1 = {
      app: 'moshpit', version: 1,
      media: [{ id: 'm1', name: 'a.png', hash: 'aa', width: 10, height: 20, origin: 'file', path: 'a.png' }],
      comps: [{
        id: 'main', name: 'Main', seed: 5, longSide: 1024, aspect: '1:1', background: 'black',
        tracks: [{ id: 't1', clips: [{ id: 'c1', sources: ['m1'], base: { mode: 'single' }, chain: [{ id: 'fx_1', type: 'rgb', on: true, params: {}, seedMode: { kind: 'fixed' } }] }] }],
      }],
      presets: [], tempo: null, modulators: [], routings: [],
    };
    const d = fromProject(JSON.stringify(v1), (rel) => '/p/' + rel);
    expect(d.timing).toEqual({ fps: 30, frames: 1 });
    expect(d.sources).toEqual([{ ...v1.media[0], path: '/p/a.png' }]);
    expect(d.still).toMatchObject({ seed: 5, aspect: '1:1', background: 'black' });
    expect(d.still.clip.chain[0].params.rx).toBeDefined();
  });

  it('rejects files from newer versions and non-projects', () => {
    expect(() => migrate({ app: 'moshpit', version: PROJECT_VERSION + 1 })).toThrow(/newer Moshpit/);
    expect(() => migrate({ app: 'other', version: 1 })).toThrow(/not a Moshpit project/);
  });

  it('runs migrations in order', () => {
    MIGRATIONS[0] = (p) => ({ ...p, comps: [], migrated: true });
    try {
      expect(migrate({ app: 'moshpit', version: 0 })).toMatchObject({ version: 2, migrated: true });
    } finally {
      delete MIGRATIONS[0];
    }
  });
});
