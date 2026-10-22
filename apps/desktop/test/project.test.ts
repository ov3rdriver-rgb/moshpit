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

  it('rejects files from newer versions and non-projects', () => {
    expect(() => migrate({ app: 'moshpit', version: PROJECT_VERSION + 1 })).toThrow(/newer Moshpit/);
    expect(() => migrate({ app: 'other', version: 1 })).toThrow(/not a Moshpit project/);
  });

  it('runs migrations in order', () => {
    MIGRATIONS[0] = (p) => ({ ...p, migrated: true });
    try {
      expect(migrate({ app: 'moshpit', version: 0 })).toMatchObject({ version: 1, migrated: true });
    } finally {
      delete MIGRATIONS[0];
    }
  });
});
