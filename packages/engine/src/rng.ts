import type { Rng } from './types';

export function mulberry32(a: number): Rng {
  return function () {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** FNV-1a, 32-bit. */
export function hashStr(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

/**
 * Per-instance RNG. `seedKey` is the instance id for new instances, or the
 * prototype's "<chainIndex>:<type>" for instances imported from v1 presets/recipes,
 * so legacy looks reproduce exactly. seedIndex 0 (stills) keeps the legacy string.
 */
export function instanceRng(projectSeed: number, seedKey: string, seedIndex = 0): Rng {
  const s = seedIndex ? `${projectSeed}:${seedKey}:${seedIndex}` : `${projectSeed}:${seedKey}`;
  return mulberry32(hashStr(s));
}
export const baseMixRng = (projectSeed: number) => mulberry32(hashStr(projectSeed + ':base'));
