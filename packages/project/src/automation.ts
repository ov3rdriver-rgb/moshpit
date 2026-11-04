// Automation tracks and clips: curve clips play shared patterns (linked copies change together); audio clips
// follow a feature of an audio track. Presets generate tempo-synced shapes.
import {
  AUDIO_FEATURES, compBases, compEffects, GENERATORS, normalize, patternValue, resolveParams, targetDef, trackProp, type AudioDrive, type AutoClip, type AutoTarget, type AutoTrack, type CurvePoint, type Pattern,
} from '@moshpit/engine';
import { COMMANDS, type ArgSpec, type CommandDef } from './commands';
import { comp, uid, type Project } from './model';
import { framesPerBeat } from './timing';

const def = (d: CommandDef) => {
  COMMANDS[d.name] = d;
};
const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const int = (description: string, optional = false, min?: number): ArgSpec => ({ type: 'integer', description, optional, min });
const num = (description: string, optional = false, min?: number, max?: number): ArgSpec => ({ type: 'number', description, optional, min, max });
const bool = (description: string, optional = false): ArgSpec => ({ type: 'boolean', description, optional });
const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });

export const PRESETS = ['flat', 'ramp up', 'ramp down', 'sine', 'triangle', 'square', 'saw', 'random steps'] as const;
export type Preset = (typeof PRESETS)[number];

/**
 * A pattern's points with a run of drawn steps written over them (the pencil tool): `steps` maps a step index to
 * its value, each step `q` frames long, so step k holds its value over [k·q, (k+1)·q). The points under the run
 * go; the curve before it is left alone (its last segment runs into the first step), and after the run a point
 * brings the curve back to what it was there, in the shape it had. In a looping pattern of `length` frames a run
 * reaching the end just wraps.
 */
export function drawSteps(points: CurvePoint[], steps: Map<number, number>, q: number, length: number, loop: boolean): CurvePoint[] {
  const ks = [...steps.keys()].sort((a, b) => a - b);
  if (!ks.length) return points;
  const lo = ks[0] * q, hi = (ks[ks.length - 1] + 1) * q, eps = 1e-6;
  const pat: Pattern = { id: '', length, points };
  const after = patternValue(pat, hi);
  const before = [...points].reverse().find((p) => p.t <= hi + eps);
  const out = points.filter((p) => p.t < lo - eps || p.t > hi + eps);
  for (const k of ks) out.push({ t: k * q, v: steps.get(k)!, shape: 'hold', tension: 0 });
  if (!loop || hi < length - eps) out.push({ t: hi, v: after, shape: before?.shape ?? 'linear', tension: before?.tension ?? 0 });
  return out.sort((a, b) => a.t - b.t);
}

export function locateAutoTrack(p: Project, id: string) {
  for (const c of p.comps) {
    const i = c.automation.findIndex((t) => t.id === id);
    if (i >= 0) return { comp: c, track: c.automation[i], index: i };
  }
  throw new Error(`No automation track ${id}.`);
}

export function locateAutoClip(p: Project, id: string) {
  for (const c of p.comps)
    for (const t of c.automation) {
      const i = t.clips.findIndex((k) => k.id === id);
      if (i >= 0) return { comp: c, track: t, clip: t.clips[i], index: i };
    }
  throw new Error(`No automation clip ${id}.`);
}

const pt = (t: number, v: number, shape: CurvePoint['shape'] = 'linear'): CurvePoint => ({ t, v, shape, tension: 0 });

/**
 * Points for a preset over `length` frames, one cycle long (the clip loops it). `seed` makes random steps
 * reproducible; `steps` sets how many random steps a cycle has.
 */
export function presetPoints(preset: Preset, length: number, current = 0.5, seed = 1, steps = 4): CurvePoint[] {
  const L = Math.max(2, length);
  switch (preset) {
    case 'flat': return [pt(0, current), pt(L, current)];
    case 'ramp up': return [pt(0, 0), pt(L, 1)];
    case 'ramp down': return [pt(0, 1), pt(L, 0)];
    case 'saw': return [pt(0, 0), pt(L - 1, 1, 'hold'), pt(L, 0)];
    case 'triangle': return [pt(0, 0), pt(L / 2, 1), pt(L, 0)];
    case 'square': return [pt(0, 1, 'hold'), pt(L / 2, 0, 'hold'), pt(L, 1)];
    case 'sine':
      // Four eased segments trace a sine closely enough for automation.
      return [
        { t: 0, v: 0.5, shape: 'curve', tension: -0.4 },
        { t: L / 4, v: 1, shape: 'curve', tension: 0.4 },
        { t: L / 2, v: 0.5, shape: 'curve', tension: -0.4 },
        { t: (3 * L) / 4, v: 0, shape: 'curve', tension: 0.4 },
        pt(L, 0.5),
      ];
    case 'random steps': {
      let s = seed >>> 0 || 1;
      const rnd = () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296);
      const n = Math.max(1, steps), out: CurvePoint[] = [];
      for (let i = 0; i < n; i++) out.push(pt((i * L) / n, Math.round(rnd() * 100) / 100, 'hold'));
      out.push(pt(L, out[0].v));
      return out;
    }
  }
}

export function checkTarget(p: Project, compId: string, t: AutoTarget) {
  const d = targetDef(comp(p, compId), t, p.media);
  if (!d) throw new Error('That automation target no longer exists in this comp.');
  if (!(d.kind === 'number' || d.kind === 'enum' || d.kind === 'bool')) throw new Error(`${d.label} can't be automated.`);
  return d;
}

/** The target's current value, normalised (so a new curve starts where the slider is). */
function currentValue(p: Project, compId: string, t: AutoTarget): number {
  const c = comp(p, compId), d = checkTarget(p, compId, t);
  if ('macro' in t) return (c.macros ?? []).find((m) => m.id === t.macro)?.value ?? 0;
  if ('track' in t) return trackProp(c, t) ?? (t.prop === 'send' ? 0 : 1);
  if ('base' in t) {
    const k = compBases(c).find((x) => x.id === t.base);
    return normalize(d, (k?.base as Record<string, unknown>)?.[t.param]);
  }
  if ('media' in t) {
    const g = p.media.find((m) => m.id === t.media)?.generator;
    return g ? normalize(d, (resolveParams(GENERATORS[g.type]?.params ?? {}, g.params) as Record<string, unknown>)[t.param]) : 0;
  }
  const fx = compEffects(c).find((f) => f.id === t.effect);
  return normalize(d, fx?.params[t.param]);
}

const DEFAULT_DRIVE: Omit<AudioDrive, 'track'> = { feature: 'level', amount: 0.5, attack: 10, release: 150, invert: false };

function settle(clips: AutoClip[], keep: string) {
  const k = clips.find((c) => c.id === keep)!, end = k.start + k.length;
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    if (c.id === keep) continue;
    const ce = c.start + c.length;
    if (ce <= k.start || c.start >= end) continue;
    if (c.start >= k.start && ce <= end) clips.splice(i, 1);
    else if (c.start < k.start && ce > end) {
      clips.push({ ...structuredClone(c), id: uid('auto'), start: end, length: ce - end, offset: (c.offset ?? 0) + (end - c.start) });
      c.length = k.start - c.start;
    } else if (c.start < k.start) c.length = k.start - c.start;
    else {
      c.offset = (c.offset ?? 0) + (end - c.start);
      c.length = ce - end;
      c.start = end;
    }
  }
  clips.sort((a, b) => a.start - b.start);
}

def({
  name: 'auto.addTrack',
  description: 'Add an automation track to a comp. Returns its id.',
  args: { comp: str('Comp id'), name: str('Name', true) },
  apply(p, a) {
    const c = comp(p, a.comp as string), t: AutoTrack = { id: uid('autotrk'), name: (a.name as string) ?? `Automation ${c.automation.length + 1}`, mute: false, clips: [] };
    c.automation.push(t);
    return t.id;
  },
});
def({
  name: 'auto.removeTrack',
  description: 'Remove an automation track and its clips.',
  args: { track: str('Automation track id') },
  apply(p, a) {
    const { comp: c, index } = locateAutoTrack(p, a.track as string);
    c.automation.splice(index, 1);
    prunePatterns(p);
  },
});
def({
  name: 'auto.setTrack',
  description: 'Rename or mute an automation track.',
  args: { track: str('Automation track id'), name: str('Name', true), mute: bool('Muted', true) },
  apply(p, a) {
    const { track } = locateAutoTrack(p, a.track as string);
    if (a.name !== undefined) track.name = a.name as string;
    if (a.mute !== undefined) track.mute = a.mute as boolean;
  },
});
def({
  name: 'auto.addClip',
  description:
    'Add an automation clip driving a param. kind "curve" plays a new pattern (from a preset, cycling every `beats` beats; default: flat at the current value); kind "audio" follows an audio track. Returns its id.',
  args: {
    track: str('Automation track id'), start: int('First frame', false, 0), length: int('Length in frames', false, 1),
    target: json('What it drives', '{effect:id, param} | {base:clipId, param} | {track:id, prop:"opacity"} | {track:id, prop:"send", to:returnId} | {media:generatorId, param}'),
    kind: { type: 'enum', description: 'curve or audio', options: ['curve', 'audio'] },
    preset: { type: 'enum', description: 'Curve preset', options: PRESETS, optional: true },
    beats: num('Preset cycle length in beats (default: the whole clip)', true, 0.0625),
    audio: json('Audio drive', '{track, feature?, amount?, attack?, release?, invert?}', true),
  },
  apply(p, a) {
    const { comp: c, track } = locateAutoTrack(p, a.track as string), target = a.target as AutoTarget;
    checkTarget(p, c.id, target);
    const clip: AutoClip = { id: uid('auto'), start: a.start as number, length: a.length as number, target, kind: a.kind as AutoClip['kind'] };
    if (clip.kind === 'curve') {
      const beats = a.beats as number | undefined;
      const len = beats ? Math.max(2, Math.round(beats * framesPerBeat(p.tempo, c.fps))) : clip.length;
      const pat: Pattern = { id: uid('pat'), length: len, points: presetPoints((a.preset as Preset) ?? 'flat', len, currentValue(p, c.id, target), clip.start + 1) };
      p.patterns[pat.id] = pat;
      clip.pattern = pat.id;
      clip.loop = !!beats;
    } else {
      const drive = { ...DEFAULT_DRIVE, ...(a.audio as Partial<AudioDrive>) } as AudioDrive;
      if (!drive.track) drive.track = c.audio.find((t) => t.clips.length)?.id ?? '';
      if (!c.audio.some((t) => t.id === drive.track)) throw new Error('Audio automation needs an audio track to follow.');
      if (!AUDIO_FEATURES.includes(drive.feature)) throw new Error(`Unknown audio feature ${drive.feature}.`);
      clip.audio = drive;
    }
    track.clips.push(clip);
    settle(track.clips, clip.id);
    return clip.id;
  },
});
def({
  name: 'auto.moveClip',
  description: 'Move an automation clip to a start frame, optionally onto another automation track of the same comp.',
  args: { clip: str('Automation clip id'), start: int('First frame', false, 0), track: str('Destination automation track', true) },
  apply(p, a) {
    const { comp: c, track, clip, index } = locateAutoClip(p, a.clip as string);
    clip.start = a.start as number;
    let dest = track;
    if (a.track && a.track !== track.id) {
      const t = locateAutoTrack(p, a.track as string);
      if (t.comp.id !== c.id) throw new Error('Automation clips move within one comp.');
      track.clips.splice(index, 1);
      t.track.clips.push(clip);
      dest = t.track;
    }
    settle(dest.clips, clip.id);
  },
});
def({
  name: 'auto.trimClip',
  description: 'Move an automation clip edge. Trimming the start moves where the clip reads its pattern, so the curve stays put.',
  args: { clip: str('Automation clip id'), edge: { type: 'enum', description: 'Which edge', options: ['start', 'end'] }, frame: int('Frame', false, 0) },
  apply(p, a) {
    const { track, clip } = locateAutoClip(p, a.clip as string), f = a.frame as number, end = clip.start + clip.length;
    if (a.edge === 'end') clip.length = Math.max(1, f - clip.start);
    else {
      const ns = Math.max(0, Math.min(f, end - 1));
      clip.offset = (clip.offset ?? 0) + (ns - clip.start);
      clip.start = ns;
      clip.length = end - ns;
    }
    settle(track.clips, clip.id);
  },
});
def({
  name: 'auto.splitClip',
  description: 'Split an automation clip at a frame (both halves share the pattern). Returns the second part\'s id.',
  args: { clip: str('Automation clip id'), frame: int('Frame', false, 0) },
  apply(p, a) {
    const { track, clip } = locateAutoClip(p, a.clip as string), f = a.frame as number;
    if (f <= clip.start || f >= clip.start + clip.length) throw new Error('The split frame must be inside the clip.');
    const second: AutoClip = { ...structuredClone(clip), id: uid('auto'), start: f, length: clip.start + clip.length - f, offset: (clip.offset ?? 0) + (f - clip.start) };
    clip.length = f - clip.start;
    track.clips.push(second);
    track.clips.sort((x, y) => x.start - y.start);
    return second.id;
  },
});
def({
  name: 'auto.removeClip',
  description: 'Remove an automation clip.',
  args: { clip: str('Automation clip id') },
  apply(p, a) {
    const { track, index } = locateAutoClip(p, a.clip as string);
    track.clips.splice(index, 1);
    prunePatterns(p);
  },
});
def({
  name: 'auto.setClip',
  description: 'Change an automation clip: its target, looping, pattern offset, or audio drive settings (merged).',
  args: {
    clip: str('Automation clip id'), target: json('New target', 'AutoTarget', true), loop: bool('Repeat the pattern', true),
    offset: int('Frames into the pattern where the clip starts', true, 0), audio: json('Audio drive changes', 'Partial<AudioDrive>', true),
  },
  apply(p, a) {
    const { comp: c, clip } = locateAutoClip(p, a.clip as string);
    if (a.target) {
      checkTarget(p, c.id, a.target as AutoTarget);
      clip.target = a.target as AutoTarget;
    }
    if (a.loop !== undefined) clip.loop = a.loop as boolean;
    if (a.offset !== undefined) clip.offset = a.offset as number;
    if (a.audio) {
      if (clip.kind !== 'audio' || !clip.audio) throw new Error('Only audio automation clips have audio settings.');
      clip.audio = { ...clip.audio, ...(a.audio as Partial<AudioDrive>) };
      if (!AUDIO_FEATURES.includes(clip.audio.feature)) throw new Error(`Unknown audio feature ${clip.audio.feature}.`);
    }
  },
});
def({
  name: 'auto.setPoints',
  description: 'Replace the points of an automation clip\'s pattern (every linked copy changes). Points are {t (frames), v (0–1), shape, tension}.',
  args: { clip: str('Curve automation clip id'), points: json('Points', 'CurvePoint[]'), length: int('Pattern length in frames', true, 1) },
  apply(p, a) {
    const { clip } = locateAutoClip(p, a.clip as string);
    const pat = clip.pattern && p.patterns[clip.pattern];
    if (!pat) throw new Error('Only curve automation clips have points.');
    const pts = (a.points as CurvePoint[]).map((q) => ({
      t: Math.max(0, Number(q.t)), v: Math.max(0, Math.min(1, Number(q.v))),
      shape: (['linear', 'hold', 'curve'].includes(q.shape) ? q.shape : 'linear') as CurvePoint['shape'], tension: Math.max(-1, Math.min(1, Number(q.tension) || 0)),
    }));
    if (!pts.length) throw new Error('A curve needs at least one point.');
    pat.points = pts.sort((x, y) => x.t - y.t);
    if (a.length !== undefined) pat.length = a.length as number;
  },
});
def({
  name: 'auto.preset',
  description: 'Replace an automation clip\'s curve with a preset, cycling every `beats` beats (looped), or once over the clip.',
  args: { clip: str('Curve automation clip id'), preset: { type: 'enum', description: 'Preset', options: PRESETS }, beats: num('Cycle length in beats', true, 0.0625), steps: int('Random steps per cycle', true, 1) },
  apply(p, a) {
    const { comp: c, clip } = locateAutoClip(p, a.clip as string);
    const pat = clip.pattern && p.patterns[clip.pattern];
    if (!pat) throw new Error('Only curve automation clips have a curve.');
    const beats = a.beats as number | undefined;
    const len = beats ? Math.max(2, Math.round(beats * framesPerBeat(p.tempo, c.fps))) : clip.length;
    pat.length = len;
    pat.points = presetPoints(a.preset as Preset, len, currentValue(p, c.id, clip.target), clip.start + 1, (a.steps as number) ?? 4);
    clip.loop = !!beats;
    clip.offset = 0;
  },
});
def({
  name: 'auto.duplicateClip',
  description: 'Copy an automation clip (by default right after itself). Linked copies share the pattern; unlinked get their own copy. Returns the new id.',
  args: { clip: str('Automation clip id'), start: int('First frame', true, 0), linked: bool('Share the pattern (default true)', true) },
  apply(p, a) {
    const { track, clip } = locateAutoClip(p, a.clip as string);
    const copy: AutoClip = { ...structuredClone(clip), id: uid('auto'), start: (a.start as number) ?? clip.start + clip.length };
    if (a.linked === false && clip.pattern) {
      const pat = structuredClone(p.patterns[clip.pattern]);
      pat.id = uid('pat');
      p.patterns[pat.id] = pat;
      copy.pattern = pat.id;
    }
    track.clips.push(copy);
    settle(track.clips, copy.id);
    return copy.id;
  },
});
def({
  name: 'auto.makeUnique',
  description: 'Give a linked automation clip its own copy of the pattern, so editing it no longer changes the others.',
  args: { clip: str('Automation clip id') },
  apply(p, a) {
    const { clip } = locateAutoClip(p, a.clip as string);
    if (!clip.pattern) return;
    const pat = structuredClone(p.patterns[clip.pattern]);
    pat.id = uid('pat');
    p.patterns[pat.id] = pat;
    clip.pattern = pat.id;
  },
});

/** How many clips share a pattern (2+ means linked). */
export const patternUses = (p: Project, id: string) => p.comps.reduce((n, c) => n + c.automation.reduce((m, t) => m + t.clips.filter((k) => k.pattern === id).length, 0), 0);

/** Patterns no clip uses any more (removed on save). */
export function prunePatterns(p: Project) {
  const used = new Set(p.comps.flatMap((c) => c.automation.flatMap((t) => t.clips.map((k) => k.pattern)).filter(Boolean)));
  for (const id of Object.keys(p.patterns)) if (!used.has(id)) delete p.patterns[id];
}
