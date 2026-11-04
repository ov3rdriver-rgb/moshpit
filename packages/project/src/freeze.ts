// A freeze's dependency signature: everything the track's own render reads, hashed, so the app can tell a frozen
// video that no longer matches its track (stale) from a fresh one, and offer to refreeze it.
import { clipChains, sourcesOf, type AutoTarget, type Comp, type Track } from '@moshpit/engine';
import { locateTrack, type Project } from './model';

/** FNV-1a over a string, as 8 hex digits: cheap and stable across runs. */
function fnv(s: string) {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(16).padStart(8, '0');
}

/** The comps a comp's clips show, recursively (a nested comp's tracks are part of what renders). */
function nested(p: Project, c: Comp, seen: Set<string>): Comp[] {
  const out: Comp[] = [];
  for (const t of c.tracks)
    for (const k of t.clips)
      for (const s of sourcesOf(k)) {
        if (!('comp' in s) || seen.has(s.comp)) continue;
        seen.add(s.comp);
        const n = p.comps.find((x) => x.id === s.comp);
        if (n) out.push(n, ...nested(p, n, seen));
      }
  return out;
}

/**
 * What a track's own picture depends on, as a signature: the track's clips and insert (less the freeze and the
 * mixer settings, which stay live), the comp's size, rate, seed and background, the tempo (musical seed modes),
 * the media and generators its clips show, the comps they nest (in full), the tracks under it where a clip mixes
 * from below, and the automation (with its curves) that targets any of that. Equal signatures mean the frozen
 * video still matches.
 */
export function freezeSignature(p: Project, trackId: string): string {
  const { comp: c, track, index } = locateTrack(p, trackId);
  const { frozen: _f, mute: _m, solo: _s, blend: _b, opacity: _o, sends: _d, autoSelect: _a, locked: _l, ...own } = track;
  void _f; void _m; void _s; void _b; void _o; void _d; void _a; void _l;
  const seen = new Set<string>([c.id]);
  const usesBelow = track.clips.some((k) => sourcesOf(k).some((s) => 'below' in s));
  const below = usesBelow ? c.tracks.slice(index + 1) : [];
  // The tracks whose clips render into this picture, and the comps they nest.
  const tracks: Track[] = [track, ...below];
  const comps: Comp[] = [];
  for (const t of tracks) comps.push(...nested(p, { ...c, tracks: [t] }, seen));
  const mediaIds = new Set<string>(), effects = new Set<string>(), bases = new Set<string>();
  const collect = (ts: Track[]) => {
    for (const t of ts) {
      for (const f of t.chain ?? []) effects.add(f.id);
      for (const k of t.clips) {
        bases.add(k.id);
        for (const n of k.graph?.nodes ?? []) bases.add(n.id);
        for (const f of clipChains(k).flat()) effects.add(f.id);
        for (const s of sourcesOf(k)) if ('media' in s) mediaIds.add(s.media);
      }
    }
  };
  collect(tracks);
  for (const x of comps) collect(x.tracks);
  const belowIds = new Set(below.map((t) => t.id));
  const settingInScope = (t: AutoTarget): boolean =>
    'effect' in t ? effects.has(t.effect) : 'base' in t ? bases.has(t.base) : 'media' in t ? mediaIds.has(t.media) : 'macro' in t ? false : belowIds.has(t.track);
  // Macros that turn anything in scope count (with their values), and so does automation on them.
  const macros = [c, ...comps].flatMap((x) => x.macros ?? []).map((m) => ({ ...m, maps: m.maps.filter((x) => settingInScope(x.target)) })).filter((m) => m.maps.length);
  const macroIds = new Set(macros.map((m) => m.id));
  const inScope = (t: AutoTarget): boolean => ('macro' in t ? macroIds.has(t.macro) : settingInScope(t));
  const automation = [c, ...comps].flatMap((x) => x.automation ?? []).map((tr) => ({
    mute: tr.mute,
    clips: tr.clips.filter((k) => inScope(k.target)),
  })).filter((tr) => tr.clips.length);
  const patterns = Object.fromEntries([...new Set(automation.flatMap((tr) => tr.clips.map((k) => k.pattern)))].filter((id): id is string => !!id).map((id) => [id, p.patterns[id]]));
  const media = p.media.filter((m) => mediaIds.has(m.id)).map((m) => [m.id, m.hash, m.generator, m.width, m.height]);
  const body = {
    own, comp: { fps: c.fps, frames: c.frames, longSide: c.longSide, aspect: c.aspect, background: c.background, seed: c.seed },
    tempo: p.tempo, automation, patterns, media, comps, below, macros,
  };
  return fnv(JSON.stringify(body));
}

/** Whether a frozen track's video no longer matches what it would render now (fresh when the freeze has no signature). */
export function freezeStale(p: Project, trackId: string): boolean {
  const { track } = locateTrack(p, trackId);
  return !!track.frozen?.sig && track.frozen.sig !== freezeSignature(p, trackId);
}
