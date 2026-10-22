// The command layer: every edit to a project is a named command with a typed argument schema.
// The UI, undo history, and (from M7) the CLI, JSON-RPC and MCP adapters all go through `runCommand`.
import {
  applyRecipe, BASE_PARAMS, compDependsOn, defaultStill, EFFECTS, importPresetV1, makeInstance, RECIPES, resolveParams,
  TRACK_BLENDS, type ClipSource, type EffectInstance, type MediaItem, type SeedMode,
} from '@moshpit/engine';
import { chainOf, comp, locateClip, locateEffect, locateTrack, newClip, newComp, newTrack, uid, type Project } from './model';

/** Argument types, chosen to map onto JSON Schema for the M7 adapters. */
export type ArgSpec =
  | { type: 'string'; description: string; optional?: boolean }
  | { type: 'number'; description: string; optional?: boolean; min?: number; max?: number }
  | { type: 'integer'; description: string; optional?: boolean; min?: number; max?: number }
  | { type: 'boolean'; description: string; optional?: boolean }
  | { type: 'enum'; description: string; options: readonly string[]; optional?: boolean }
  /** Any JSON value; `shape` documents it. */
  | { type: 'json'; description: string; shape: string; optional?: boolean };

export interface CommandDef {
  name: string;
  description: string;
  args: Record<string, ArgSpec>;
  /** Mutates a draft copy of the project. May return a result (e.g. a new id). */
  apply(draft: Project, args: Record<string, unknown>): unknown;
}

export const COMMANDS: Record<string, CommandDef> = {};
const def = (d: CommandDef) => { COMMANDS[d.name] = d; };

const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const int = (description: string, optional = false, min?: number): ArgSpec => ({ type: 'integer', description, optional, min });
const num = (description: string, optional = false, min?: number, max?: number): ArgSpec => ({ type: 'number', description, optional, min, max });
const bool = (description: string, optional = false): ArgSpec => ({ type: 'boolean', description, optional });
const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });

function validate(d: CommandDef, args: Record<string, unknown>) {
  for (const [k, spec] of Object.entries(d.args)) {
    const v = args[k];
    if (v === undefined) {
      if (!spec.optional) throw new Error(`${d.name}: missing argument "${k}".`);
      continue;
    }
    const bad = (why: string) => new Error(`${d.name}: "${k}" ${why}.`);
    switch (spec.type) {
      case 'string': if (typeof v !== 'string') throw bad('must be a string'); break;
      case 'boolean': if (typeof v !== 'boolean') throw bad('must be true or false'); break;
      case 'enum': if (!spec.options.includes(v as string)) throw bad(`must be one of ${spec.options.join(', ')}`); break;
      case 'number':
      case 'integer':
        if (typeof v !== 'number' || !Number.isFinite(v)) throw bad('must be a number');
        if (spec.type === 'integer' && !Number.isInteger(v)) throw bad('must be a whole number');
        if (spec.min !== undefined && v < spec.min) throw bad(`must be at least ${spec.min}`);
        if (spec.max !== undefined && v > spec.max) throw bad(`must be at most ${spec.max}`);
        break;
    }
  }
  for (const k of Object.keys(args)) if (!(k in d.args)) throw new Error(`${d.name}: unknown argument "${k}".`);
}

/** Run a command on a project: returns a new project (the input is untouched) and the command's result. */
export function runCommand(p: Project, name: string, args: Record<string, unknown> = {}): { project: Project; result: unknown } {
  const d = COMMANDS[name];
  if (!d) throw new Error(`Unknown command "${name}".`);
  validate(d, args);
  const draft = structuredClone(p);
  const result = d.apply(draft, args);
  return { project: draft, result };
}

// ---------- helpers ----------

/** Keep a track's clips sorted and non-overlapping: a moved or grown clip trims what it lands on. */
function settle(clips: { id: string; start: number; length: number }[], keep: string) {
  const k = clips.find((c) => c.id === keep)!;
  const end = k.start + k.length;
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    if (c.id === keep) continue;
    const ce = c.start + c.length;
    if (ce <= k.start || c.start >= end) continue;
    if (c.start >= k.start && ce <= end) clips.splice(i, 1); // covered: removed
    else if (c.start < k.start) c.length = k.start - c.start; // overlaps our head: trim its tail
    else { c.length = ce - end; c.start = end; } // overlaps our tail: trim its head
  }
  clips.sort((a, b) => a.start - b.start);
}

const mediaLength = (p: Project, sources: ClipSource[], fps: number) => {
  for (const s of sources) {
    if ('media' in s) {
      const m = p.media.find((x) => x.id === s.media);
      if (m?.video) return Math.max(1, Math.round((m.video.duration - (s.in ?? 0)) * fps));
    } else {
      const c = p.comps.find((x) => x.id === s.comp);
      if (c) return Math.max(1, c.frames - (s.in ?? 0));
    }
  }
  return null;
};

function checkSource(p: Project, compId: string, s: ClipSource) {
  if ('media' in s) {
    if (!p.media.some((m) => m.id === s.media)) throw new Error(`No media ${s.media}.`);
  } else {
    comp(p, s.comp);
    if (compDependsOn(p, s.comp, compId)) throw new Error('A comp cannot contain itself.');
  }
}

/** When a still comp (1 frame) gets its first video, it takes the video's rate and length. */
function adoptVideoTiming(p: Project, compId: string, sources: ClipSource[]) {
  const c = comp(p, compId);
  if (c.frames > 1) return;
  const v = sources.map((s) => ('media' in s ? p.media.find((m) => m.id === s.media) : undefined)).find((m) => m?.video);
  if (!v?.video) return;
  const old = c.frames;
  c.fps = v.video.fps;
  setCompFrames(c, v.video.frames, old);
}

/** Change a comp's length; clips that ran to the old end keep running to the new end. */
function setCompFrames(c: Project['comps'][number], frames: number, old = c.frames) {
  c.frames = frames;
  for (const t of c.tracks)
    for (const k of t.clips) {
      if (k.start + k.length >= old) k.length = Math.max(1, frames - k.start);
      if (k.start >= frames) k.length = 0;
    }
  for (const t of c.tracks) t.clips = t.clips.filter((k) => k.length > 0);
}

// ---------- media ----------

def({
  name: 'media.add',
  description: 'Add a media item (already probed by the host) to the project library.',
  args: { item: json('The media item', 'MediaItem: {id,name,hash,width,height,origin,path?,video?}') },
  apply(p, a) {
    const item = a.item as MediaItem;
    if (!item?.id) throw new Error('media.add: item needs an id.');
    if (!p.media.some((m) => m.id === item.id)) p.media.push(item);
    return item.id;
  },
});
def({
  name: 'media.relink',
  description: 'Point a media item at a new file (keeps its id, so every clip using it follows).',
  args: { media: str('Media id'), item: json('The replacement, freshly probed', 'MediaItem') },
  apply(p, a) {
    const i = p.media.findIndex((m) => m.id === a.media);
    if (i < 0) throw new Error(`No media ${a.media}.`);
    p.media[i] = { ...(a.item as MediaItem), id: a.media as string };
  },
});

// ---------- comps ----------

def({
  name: 'comp.add',
  description: 'Add an empty comp (one track, no clips). Returns its id.',
  args: { name: str('Name', true), fps: num('Frames per second', true, 1, 240), frames: int('Length in frames', true, 1) },
  apply(p, a) {
    const main = comp(p, p.mainComp);
    const c = newComp((a.name as string) ?? `Comp ${p.comps.length + 1}`, {
      fps: (a.fps as number) ?? main.fps, frames: (a.frames as number) ?? main.frames, longSide: main.longSide, seed: main.seed,
    });
    p.comps.push(c);
    return c.id;
  },
});
def({
  name: 'comp.set',
  description: 'Change comp settings. Changing the length keeps clips that ran to the end running to the new end.',
  args: {
    comp: str('Comp id'), name: str('Name', true), fps: num('Frames per second', true, 1, 240), frames: int('Length in frames', true, 1),
    longSide: int('Render long side in pixels', true, 8), aspect: str('"first image" or "W:H"', true),
    background: { type: 'enum', description: 'Background', options: ['transparent', 'white', 'black'], optional: true },
    seed: int('Project seed', true, 0),
  },
  apply(p, a) {
    const c = comp(p, a.comp as string);
    if (a.frames !== undefined) setCompFrames(c, a.frames as number);
    for (const k of ['name', 'fps', 'longSide', 'aspect', 'background', 'seed'] as const)
      if (a[k] !== undefined) (c as unknown as Record<string, unknown>)[k] = a[k];
  },
});
def({
  name: 'comp.duplicate',
  description: 'Duplicate a comp with fresh ids. Returns the new id.',
  args: { comp: str('Comp id') },
  apply(p, a) {
    const src = comp(p, a.comp as string), c = structuredClone(src);
    c.id = uid('comp');
    c.name = `${src.name} copy`;
    for (const t of c.tracks) {
      t.id = uid('trk');
      for (const k of t.clips) { k.id = uid('clip'); for (const f of k.chain) f.id = makeInstance(f.type).id; }
    }
    for (const f of c.finalChain) f.id = makeInstance(f.type).id;
    p.comps.push(c);
    return c.id;
  },
});
def({
  name: 'comp.remove',
  description: 'Remove a comp that no other comp uses (the main comp cannot be removed).',
  args: { comp: str('Comp id') },
  apply(p, a) {
    if (a.comp === p.mainComp) throw new Error('The main comp cannot be removed.');
    if (p.comps.some((c) => c.id !== a.comp && compDependsOn(p, c.id, a.comp as string))) throw new Error('Another comp uses this comp.');
    p.comps = p.comps.filter((c) => c.id !== a.comp);
  },
});
def({
  name: 'comp.setMain',
  description: 'Make a comp the main comp.',
  args: { comp: str('Comp id') },
  apply(p, a) { comp(p, a.comp as string); p.mainComp = a.comp as string; },
});

// ---------- tracks ----------

def({
  name: 'track.add',
  description: 'Add a track to a comp, on top unless an index is given (0 is the top). Returns its id.',
  args: { comp: str('Comp id'), index: int('Position, 0 = top', true, 0), name: str('Name', true) },
  apply(p, a) {
    const c = comp(p, a.comp as string), t = newTrack((a.name as string) ?? `Track ${c.tracks.length + 1}`);
    c.tracks.splice(Math.min((a.index as number) ?? 0, c.tracks.length), 0, t);
    return t.id;
  },
});
def({
  name: 'track.remove',
  description: 'Remove a track and its clips (a comp keeps at least one track).',
  args: { track: str('Track id') },
  apply(p, a) {
    const { comp: c, index } = locateTrack(p, a.track as string);
    if (c.tracks.length <= 1) throw new Error('A comp needs at least one track.');
    c.tracks.splice(index, 1);
  },
});
def({
  name: 'track.set',
  description: 'Set a track\'s name, blend, opacity, mute or solo.',
  args: {
    track: str('Track id'), name: str('Name', true),
    blend: { type: 'enum', description: 'Blend mode onto the tracks below', options: TRACK_BLENDS, optional: true },
    opacity: num('Opacity 0–1', true, 0, 1), mute: bool('Muted', true), solo: bool('Soloed', true),
  },
  apply(p, a) {
    const { track } = locateTrack(p, a.track as string);
    for (const k of ['name', 'blend', 'opacity', 'mute', 'solo'] as const)
      if (a[k] !== undefined) (track as unknown as Record<string, unknown>)[k] = a[k];
  },
});
def({
  name: 'track.move',
  description: 'Move a track up (negative) or down (positive) in the stack.',
  args: { track: str('Track id'), delta: int('Positions to move') },
  apply(p, a) {
    const { comp: c, index } = locateTrack(p, a.track as string);
    const j = Math.max(0, Math.min(c.tracks.length - 1, index + (a.delta as number)));
    const [t] = c.tracks.splice(index, 1);
    c.tracks.splice(j, 0, t);
  },
});

// ---------- clips ----------

def({
  name: 'clip.add',
  description: 'Add a clip to a track. Length defaults to the first video or comp source, else to the end of the comp. Returns its id.',
  args: {
    track: str('Track id'), start: int('First frame', false, 0), length: int('Length in frames', true, 1),
    sources: json('Sources', '[{media:id, in?:seconds} | {comp:id, in?:frames}]', true),
    recipe: str('Recipe to apply (default: none)', true),
  },
  apply(p, a) {
    const { comp: c, track } = locateTrack(p, a.track as string);
    const sources = (a.sources as ClipSource[]) ?? [];
    for (const s of sources) checkSource(p, c.id, s);
    adoptVideoTiming(p, c.id, sources);
    const start = a.start as number;
    const length = (a.length as number) ?? mediaLength(p, sources, c.fps) ?? Math.max(1, c.frames - start);
    const clip = newClip(start, length, sources);
    if (a.recipe) {
      const s = applyRecipe(defaultStill(), a.recipe as string);
      clip.base = s.clip.base;
      clip.chain = s.clip.chain;
    }
    track.clips.push(clip);
    settle(track.clips, clip.id);
    if (start + length > c.frames && c.frames > 1) setCompFrames(c, start + length);
    return clip.id;
  },
});
def({
  name: 'clip.remove',
  description: 'Remove a clip.',
  args: { clip: str('Clip id') },
  apply(p, a) {
    const { track, index } = locateClip(p, a.clip as string);
    track.clips.splice(index, 1);
  },
});
def({
  name: 'clip.move',
  description: 'Move a clip to a start frame, optionally onto another track of the same comp. Clips it lands on are trimmed.',
  args: { clip: str('Clip id'), start: int('New first frame', false, 0), track: str('Destination track id', true) },
  apply(p, a) {
    const { comp: c, track, index, clip } = locateClip(p, a.clip as string);
    clip.start = a.start as number;
    let dest = track;
    if (a.track && a.track !== track.id) {
      const t = locateTrack(p, a.track as string);
      if (t.comp.id !== c.id) throw new Error('Clips move between tracks of the same comp only.');
      track.clips.splice(index, 1);
      t.track.clips.push(clip);
      dest = t.track;
    }
    settle(dest.clips, clip.id);
  },
});
def({
  name: 'clip.trim',
  description: 'Move a clip edge to a frame. Trimming the start also moves the in-points, so the content stays put.',
  args: { clip: str('Clip id'), edge: { type: 'enum', description: 'Which edge', options: ['start', 'end'] }, frame: int('Frame for the edge', false, 0) },
  apply(p, a) {
    const { comp: c, track, clip } = locateClip(p, a.clip as string);
    const f = a.frame as number, end = clip.start + clip.length;
    if (a.edge === 'end') clip.length = Math.max(1, f - clip.start);
    else {
      const ns = Math.min(f, end - 1), d = ns - clip.start;
      clip.start = ns;
      clip.length = end - ns;
      shiftIns(p, clip.sources, d, c.fps);
    }
    settle(track.clips, clip.id);
  },
});
def({
  name: 'clip.slip',
  description: 'Slide a clip\'s content under it by a number of frames, keeping its position and length.',
  args: { clip: str('Clip id'), delta: int('Frames (positive shows later content)') },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string);
    shiftIns(p, clip.sources, a.delta as number, c.fps);
  },
});
def({
  name: 'clip.split',
  description: 'Split a clip at a comp frame into two clips. Returns the id of the second.',
  args: { clip: str('Clip id'), frame: int('Comp frame to split at', false, 0) },
  apply(p, a) {
    const { comp: c, track, clip } = locateClip(p, a.clip as string);
    const f = a.frame as number;
    if (f <= clip.start || f >= clip.start + clip.length) throw new Error('The split frame must be inside the clip.');
    const second = structuredClone(clip);
    second.id = uid('clip');
    // The second half keeps the same instance seeds (seedKey), so its look continues.
    second.chain = second.chain.map((fx: EffectInstance) => ({ ...fx, id: makeInstance(fx.type).id, seedKey: fx.seedKey ?? fx.id }));
    second.start = f;
    second.length = clip.start + clip.length - f;
    shiftIns(p, second.sources, f - clip.start, c.fps);
    clip.length = f - clip.start;
    track.clips.push(second);
    track.clips.sort((x, y) => x.start - y.start);
    return second.id;
  },
});

/** Shift every source's in-point by `frames` comp frames (seconds for videos, frames for comps), never below 0. */
function shiftIns(p: Project, sources: ClipSource[], frames: number, fps: number) {
  for (const s of sources) {
    if ('media' in s) {
      const m = p.media.find((x) => x.id === s.media);
      if (m?.video) s.in = Math.max(0, Math.round(((s.in ?? 0) + frames / fps) * 1e6) / 1e6);
    } else s.in = Math.max(0, (s.in ?? 0) + frames);
  }
}

// ---------- clip sources ----------

def({
  name: 'source.add',
  description: 'Add a source to a clip (a media item or another comp). Returns its index.',
  args: { clip: str('Clip id'), source: json('The source', '{media:id, in?:seconds} | {comp:id, in?:frames}'), index: int('Position', true, 0) },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string), s = a.source as ClipSource;
    checkSource(p, c.id, s);
    adoptVideoTiming(p, c.id, [s]);
    const i = Math.min((a.index as number) ?? clip.sources.length, clip.sources.length);
    clip.sources.splice(i, 0, s);
    return i;
  },
});
def({
  name: 'source.remove',
  description: 'Remove a clip source by index.',
  args: { clip: str('Clip id'), index: int('Source index', false, 0) },
  apply(p, a) { locateClip(p, a.clip as string).clip.sources.splice(a.index as number, 1); },
});
def({
  name: 'source.move',
  description: 'Move a clip source earlier (negative) or later.',
  args: { clip: str('Clip id'), index: int('Source index', false, 0), delta: int('Positions') },
  apply(p, a) {
    const s = locateClip(p, a.clip as string).clip.sources, i = a.index as number, j = i + (a.delta as number);
    if (j < 0 || j >= s.length) return;
    [s[i], s[j]] = [s[j], s[i]];
  },
});
def({
  name: 'source.set',
  description: 'Replace a clip source, or set its in-point (seconds for videos, frames for comps).',
  args: { clip: str('Clip id'), index: int('Source index', false, 0), source: json('New source', 'ClipSource', true), in: num('In-point', true, 0) },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string), i = a.index as number;
    if (!clip.sources[i]) throw new Error(`No source ${i}.`);
    if (a.source) { checkSource(p, c.id, a.source as ClipSource); clip.sources[i] = a.source as ClipSource; }
    if (a.in !== undefined) clip.sources[i].in = a.in as number;
  },
});
def({
  name: 'resample.apply',
  description: 'Put a resampled media item into a clip: add it, replace all sources, or replace source 1.',
  args: { clip: str('Clip id'), media: str('Media id'), mode: { type: 'enum', description: 'How', options: ['add', 'replace', 'first'] } },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string), s = { media: a.media as string };
    if (a.mode === 'replace' || !clip.sources.length) clip.sources = [s];
    else if (a.mode === 'first') clip.sources[0] = s;
    else clip.sources.push(s);
  },
});

// ---------- base mix, effects, params ----------

def({
  name: 'base.set',
  description: 'Set a base-mix parameter on a clip.',
  args: { clip: str('Clip id'), key: { type: 'enum', description: 'Base-mix param', options: Object.keys(BASE_PARAMS) }, value: json('Value', 'number | string | boolean') },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string);
    clip.base = resolveParams(BASE_PARAMS, { ...clip.base, [a.key as string]: a.value });
  },
});
def({
  name: 'effect.add',
  description: 'Add an effect to a clip chain or a comp final chain ("final:<compId>"). Returns the instance id.',
  args: {
    target: str('Clip id, or final:<compId>'), type: { type: 'enum', description: 'Effect type', options: Object.keys(EFFECTS) },
    index: int('Position (default: end)', true, 0), params: json('Initial params', 'Record<string, value>', true),
  },
  apply(p, a) {
    const chain = chainOf(p, a.target as string), fx = makeInstance(a.type as string, (a.params as Record<string, unknown>) ?? {});
    chain.splice(Math.min((a.index as number) ?? chain.length, chain.length), 0, fx);
    return fx.id;
  },
});
def({
  name: 'effect.remove',
  description: 'Remove an effect instance.',
  args: { effect: str('Effect instance id') },
  apply(p, a) { const { chain, index } = locateEffect(p, a.effect as string); chain.splice(index, 1); },
});
def({
  name: 'effect.move',
  description: 'Move an effect up (negative) or down its chain.',
  args: { effect: str('Effect instance id'), delta: int('Positions') },
  apply(p, a) {
    const { chain, index } = locateEffect(p, a.effect as string), j = index + (a.delta as number);
    if (j < 0 || j >= chain.length) return;
    [chain[index], chain[j]] = [chain[j], chain[index]];
  },
});
def({
  name: 'effect.duplicate',
  description: 'Duplicate an effect right after itself. Returns the new id.',
  args: { effect: str('Effect instance id') },
  apply(p, a) {
    const { chain, index, fx } = locateEffect(p, a.effect as string);
    const copy = { ...makeInstance(fx.type, structuredClone(fx.params)), on: fx.on, seedMode: fx.seedMode };
    chain.splice(index + 1, 0, copy);
    return copy.id;
  },
});
def({
  name: 'effect.set',
  description: 'Turn an effect on or off, or set its seed mode.',
  args: { effect: str('Effect instance id'), on: bool('Enabled', true), seedMode: json('Seed mode', '{kind:"fixed"} | {kind:"everyFrame"} | {kind:"everyN", n}', true) },
  apply(p, a) {
    const { fx } = locateEffect(p, a.effect as string);
    if (a.on !== undefined) fx.on = a.on as boolean;
    if (a.seedMode !== undefined) {
      const m = a.seedMode as SeedMode;
      if (!['fixed', 'everyFrame', 'everyN'].includes(m?.kind)) throw new Error('effect.set: bad seed mode.');
      fx.seedMode = m.kind === 'everyN' ? { kind: 'everyN', n: Math.max(1, Math.round(m.n)) } : m;
    }
  },
});
def({
  name: 'param.set',
  description: 'Set an effect parameter. Values are clamped and validated against the effect\'s schema.',
  args: { effect: str('Effect instance id'), key: str('Param key'), value: json('Value', 'number | string | boolean') },
  apply(p, a) {
    const { fx } = locateEffect(p, a.effect as string), d = EFFECTS[fx.type];
    if (!(a.key as string in d.params)) throw new Error(`${d.label} has no param "${a.key}".`);
    fx.params = resolveParams(d.params, { ...fx.params, [a.key as string]: a.value });
  },
});
def({
  name: 'recipe.apply',
  description: 'Replace a clip\'s base mix and chain with a recipe (and set the comp background).',
  args: { clip: str('Clip id'), recipe: { type: 'enum', description: 'Recipe', options: Object.keys(RECIPES) } },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string);
    const s = applyRecipe(defaultStill(), a.recipe as string);
    clip.base = s.clip.base;
    clip.chain = s.clip.chain;
    c.background = s.background;
  },
});
def({
  name: 'preset.import',
  description: 'Load a v1 preset JSON into a clip (base and chain) and its comp (seed, long side, aspect, background).',
  args: { clip: str('Clip id'), preset: json('Preset', '{app:"moshpit", v:1, ...}') },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string), s = importPresetV1(a.preset);
    clip.base = s.clip.base;
    clip.chain = s.clip.chain;
    Object.assign(c, { seed: s.seed, longSide: s.longSide, aspect: s.aspect, background: s.background });
  },
});

// ---------- tempo and markers ----------

def({
  name: 'tempo.set',
  description: 'Set the tempo map: BPM, offset of the first downbeat in seconds, beats per bar.',
  args: { bpm: num('Beats per minute', true, 20, 400), offset: num('Seconds to the first downbeat', true, 0), beatsPerBar: int('Beats per bar', true, 1) },
  apply(p, a) {
    for (const k of ['bpm', 'offset', 'beatsPerBar'] as const) if (a[k] !== undefined) p.tempo[k] = a[k] as number;
  },
});
def({
  name: 'marker.add',
  description: 'Add a marker at a frame. Returns its id.',
  args: { frame: int('Frame', false, 0), name: str('Label', true) },
  apply(p, a) {
    const m = { id: uid('mk'), frame: a.frame as number, name: (a.name as string) ?? `M${p.markers.length + 1}` };
    p.markers.push(m);
    p.markers.sort((x, y) => x.frame - y.frame);
    return m.id;
  },
});
def({
  name: 'marker.remove',
  description: 'Remove a marker.',
  args: { marker: str('Marker id') },
  apply(p, a) { p.markers = p.markers.filter((m) => m.id !== a.marker); },
});
def({
  name: 'marker.set',
  description: 'Move or rename a marker.',
  args: { marker: str('Marker id'), frame: int('Frame', true, 0), name: str('Label', true) },
  apply(p, a) {
    const m = p.markers.find((x) => x.id === a.marker);
    if (!m) throw new Error(`No marker ${a.marker}.`);
    if (a.frame !== undefined) m.frame = a.frame as number;
    if (a.name !== undefined) m.name = a.name as string;
    p.markers.sort((x, y) => x.frame - y.frame);
  },
});

