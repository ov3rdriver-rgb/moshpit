import { describe, expect, test } from 'vitest';
import { offscreenRaster } from '../host/offscreen';
import {
  applyRecipe, BASE_PARAMS, defaultStill, EFFECT_LIST, PROTOTYPE_EFFECTS, exportPresetV1, importPresetV1, RECIPES, renderStill, type ParamDef,
} from '../src';
import manifest from './goldens/manifest.json';
import schema from './goldens/schema.json';
import { compare, loadPng } from './image';

const urls = import.meta.glob('./goldens/**/*.png', { query: '?url', import: 'default', eager: true }) as Record<string, string>;

type ProtoParam = { k: string; t: string; min?: number; max?: number; step?: number; d: unknown; o?: string[] };
const KIND: Record<string, ParamDef['kind']> = { range: 'number', select: 'enum', check: 'bool', color: 'color', text: 'text', source: 'source' };
/**
 * Changes the SPEC makes to prototype effects (its "New" column): params added after the prototype's, and enum
 * options appended after the prototype's. Defaults stay the prototype's, so goldens are unchanged.
 */
const EXTENSIONS: Record<string, { params?: string[]; options?: Record<string, string[]> }> = {
  face: { options: { method: ['face mesh'] } },
  tracker: { params: ['trail', 'gate', 'smooth'], options: { mode: ['face mesh'] } },
  cutout: { params: ['smooth'], options: { key: ['person (AI)', 'face (AI)', 'hair (AI)', 'clothes (AI)'] } },
};

function expectSchemaMatches(proto: ProtoParam[], ours: Record<string, ParamDef>, ext: (typeof EXTENSIONS)[string] = {}) {
  expect(Object.keys(ours)).toEqual([...proto.map((p) => p.k), ...(ext.params ?? [])]);
  for (const p of proto) {
    const d = ours[p.k];
    expect(d.kind, p.k).toBe(KIND[p.t]);
    expect(d.default, p.k).toEqual(p.d);
    if (d.kind === 'number') expect([d.min, d.max, d.step], p.k).toEqual([p.min, p.max, p.step]);
    if (d.kind === 'enum') expect(d.options, p.k).toEqual([...(p.o ?? []), ...(ext.options?.[p.k] ?? [])]);
  }
}

describe('schemas match the prototype', () => {
  // The fit keys (where a source lands in the frame) are an addition: defaults give the prototype's centre-crop.
  test('base mix', () => expectSchemaMatches(schema.base as ProtoParam[], BASE_PARAMS, { params: ['fit', 'px', 'py', 'scale', 'turn'] }));
  test('every prototype effect is ported', () => {
    expect(PROTOTYPE_EFFECTS.map((e) => e.type)).toEqual(Object.keys(schema.effects));
  });
  for (const e of PROTOTYPE_EFFECTS)
    test(e.type, () => {
      const p = (schema.effects as Record<string, { label: string; params: ProtoParam[] }>)[e.type];
      expect(e.label).toBe(p.label);
      expectSchemaMatches(p.params, e.params, EXTENSIONS[e.type]);
    });
});

describe('harness', () => {
  test('comparison catches a real difference', async () => {
    const a = await loadPng(urls['./goldens/base-single.png']), b = await loadPng(urls['./goldens/fx-rgb.png']);
    const r = compare(a, b);
    expect(r.delta > 1.5 || r.ssim < 0.97).toBe(true);
  });
});

describe('determinism', () => {
  test('same still, same seed → identical bytes', async () => {
    const srcs = await Promise.all([0, 1, 2].map((i) => loadPng(urls[`./goldens/sources/src${i}.png`])));
    const still = { ...applyRecipe(defaultStill(), 'Classic mosh'), seed: 99 };
    const a = await renderStill(still, srcs, offscreenRaster, 256), b = await renderStill(still, srcs, offscreenRaster, 256);
    expect(a.frame.data).toEqual(b.frame.data);
    const c = await renderStill({ ...still, seed: 100 }, srcs, offscreenRaster, 256);
    expect(c.frame.data).not.toEqual(a.frame.data);
  });
});

describe('presets and recipes', () => {
  test('every recipe loads', () => {
    for (const name of Object.keys(RECIPES)) {
      const s = applyRecipe(defaultStill(), name);
      expect(s.clip.chain.length).toBe(RECIPES[name].stack.length);
      s.clip.chain.forEach((f, i) => expect(f.seedKey).toBe(`${i}:${f.type}`));
    }
  });
  test('v1 preset round-trips', () => {
    const s = importPresetV1(manifest.cases.find((c) => c.id === 'recipe-classic-mosh')!.preset);
    const again = importPresetV1(JSON.parse(JSON.stringify(exportPresetV1(s))));
    expect(again.clip.base).toEqual(s.clip.base);
    expect(again.clip.chain.map((f) => [f.type, f.on, f.params, f.seedKey])).toEqual(s.clip.chain.map((f) => [f.type, f.on, f.params, f.seedKey]));
    expect([again.seed, again.longSide, again.aspect, again.background]).toEqual([s.seed, s.longSide, s.aspect, s.background]);
  });
  test('unknown effects are dropped and legacy seed keys follow the filtered order', () => {
    const s = importPresetV1({ app: 'moshpit', v: 1, stack: [{ type: 'nope' }, { type: 'rgb', on: false }, { type: 'noise', p: { grain: 9 } }] });
    expect(s.clip.chain.map((f) => f.seedKey)).toEqual(['0:rgb', '1:noise']);
    expect(s.clip.chain[0].on).toBe(false);
    expect(s.clip.chain[1].params.grain).toBe(1);
  });
  test('rejects non-presets', () => {
    expect(() => importPresetV1({ hello: 1 })).toThrow('not a Moshpit preset');
  });
});

describe('help text', () => {
  test('every effect and every param (and the base mix) has help', async () => {
    const { EFFECT_HELP, PARAM_HELP } = await import('../src');
    for (const e of EFFECT_LIST) {
      expect(EFFECT_HELP[e.type], e.type).toBeTruthy();
      for (const k of Object.keys(e.params)) expect(PARAM_HELP[e.type]?.[k], `${e.type}.${k}`).toBeTruthy();
    }
    for (const k of Object.keys(BASE_PARAMS)) expect(PARAM_HELP.base[k], `base.${k}`).toBeTruthy();
  });
});
