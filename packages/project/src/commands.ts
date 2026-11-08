// The command layer: every edit to a project is a named command with a typed argument schema.
// The UI, undo history, and (from M7) the CLI, JSON-RPC and MCP adapters all go through `runCommand`.
import {
  applyRecipe, BASE_PARAMS, compDependsOn, defaultLfo, defaultStill, EFFECTS, FIT_KEYS, generatorHash, GENERATORS, LFO_SHAPES, LFO_SYNCS, importPresetV1, makeInstance, RECIPES, resolveParams,
  clipChains, TRACK_BLENDS, type Clip, type Comp, type Graph, type ClipSource, type GeneratorSpec, type Lfo, type Marker, type ParamDef, type EffectInstance, type MediaItem, type SeedMode, type Track,
} from '@moshpit/engine';
import { chainOf, comp, locateClip, locateEffect, locateNode, locateTrack, newClip, newComp, newTrack, uid, type Project } from './model';
import { openRange, pictureOps, rippleOthers } from './autoselect';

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
/** Run after every command with the project before and the draft after (linked clips follow each other: link.ts). */
export const AFTER: ((before: Project, after: Project, name: string) => void)[] = [];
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

/** Commands a frozen track still takes: its mixer settings, its place in the stack, and freezing itself. */
const FROZEN_OK = new Set(['track.set', 'track.move', 'track.remove', 'track.freeze', 'track.flatten']);

/**
 * The frozen picture track a command would edit (by its clip, clips, effect, track or automation target), if
 * any. Such an edit wouldn't show (the proxy video plays instead), so it is refused until the track is unfrozen.
 */
export function frozenTrackOf(p: Project, name: string, a: Record<string, unknown>): Track | undefined {
  if (FROZEN_OK.has(name)) return undefined;
  const tracks = p.comps.flatMap((c) => c.tracks).filter((t) => t.frozen);
  if (!tracks.length) return undefined;
  const ids = new Set<string>();
  if (typeof a.clip === 'string') ids.add(a.clip);
  if (Array.isArray(a.clips)) for (const id of a.clips) if (typeof id === 'string') ids.add(id);
  const target = a.target as { effect?: string } | undefined;
  const fx = typeof a.effect === 'string' ? a.effect : typeof target?.effect === 'string' ? target.effect : undefined;
  return tracks.find((t) =>
    t.id === a.track || t.clips.some((k) => ids.has(k.id) || (fx !== undefined && clipChains(k).some((ch) => ch.some((f) => f.id === fx)))) ||
    (fx !== undefined && (t.chain ?? []).some((f) => f.id === fx)));
}

type Ran = { project: Project; result: unknown };
/** A hook around every runCommand (the native port's parity oracle records commands through it). */
export const TRACE: { on?: (p: Project, name: string, args: Record<string, unknown>, run: () => Ran) => Ran } = {};

/** Run a command on a project: returns a new project (the input is untouched) and the command's result. */
export function runCommand(p: Project, name: string, args: Record<string, unknown> = {}): Ran {
  return TRACE.on ? TRACE.on(p, name, args, () => run(p, name, args)) : run(p, name, args);
}

function run(p: Project, name: string, args: Record<string, unknown>): Ran {
  const d = COMMANDS[name];
  if (!d) throw new Error(`Unknown command "${name}".`);
  validate(d, args);
  const frozen = frozenTrackOf(p, name, args);
  if (frozen) throw new Error(`${frozen.name} is frozen.`);
  // Return tracks have no clips of their own.
  if (name.startsWith('clip.') && typeof args.track === 'string') {
    const t = p.comps.flatMap((c) => c.tracks).find((x) => x.id === args.track);
    if (t?.return) throw new Error(`${t.name} is a return track: it has no clips of its own, it shows what is sent to it.`);
  }
  const draft = structuredClone(p);
  const result = d.apply(draft, args);
  for (const h of AFTER) h(p, draft, name);
  return { project: draft, result };
}

// ---------- helpers ----------

/**
 * Keep a track's clips sorted and non-overlapping, as an overwrite edit: the clip `keep` wins, what it covers is
 * removed, what it overlaps is trimmed, and a clip it lands inside is split around it.
 */
function settle(p: Project, clips: Clip[], keep: string, fps: number) {
  const k = clips.find((c) => c.id === keep)!;
  const end = k.start + k.length;
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    if (c.id === keep) continue;
    const ce = c.start + c.length;
    if (ce <= k.start || c.start >= end) continue;
    if (c.start >= k.start && ce <= end) clips.splice(i, 1); // covered: removed
    else if (c.start < k.start && ce > end) {
      // Landed inside it: keep its head, and its tail after us (content continues where it was).
      const tail = cloneClip(c);
      tail.start = end;
      tail.length = ce - end;
      c.length = k.start - c.start;
      clips.push(tail);
      shiftIns(p, tail.sources, end - c.start, fps);
    } else if (c.start < k.start) c.length = k.start - c.start; // overlaps our head: trim its tail
    else {
      // Overlaps our tail: trim its head (its in-points move with it).
      shiftIns(p, c.sources, end - c.start, fps);
      c.length = ce - end;
      c.start = end;
    }
  }
  clips.sort((a, b) => a.start - b.start);
}

const mediaLength = (p: Project, sources: ClipSource[], fps: number) => {
  for (const s of sources) {
    if ('below' in s) continue;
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
  if ('below' in s) {
    if (s.below !== true) throw new Error('A "below" source is {below: true}.');
    return;
  }
  if ('media' in s) {
    const m = p.media.find((x) => x.id === s.media);
    if (!m) throw new Error(`No media ${s.media}.`);
    if (m.audio && !m.video) throw new Error(`${m.name} is audio: put it on an audio track.`);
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
  name: 'media.remove',
  description: 'Remove a media item from the project library. Refused while any clip uses it.',
  args: { media: str('Media id') },
  apply(p, a) {
    const used = p.comps.some((c) => c.tracks.some((t) => t.clips.some((k) => k.sources.some((s) => 'media' in s && s.media === a.media))));
    if (used) throw new Error('That media is used by a clip. Remove those clips first.');
    p.media = p.media.filter((m) => m.id !== a.media);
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
    // Fresh ids everywhere; remember the mapping so automation and seed keys follow their targets.
    const ids = new Map<string, string>();
    const renew = (old: string, next: string) => (ids.set(old, next), next);
    for (const t of c.tracks) {
      t.id = renew(t.id, uid('trk'));
      for (const k of t.clips) {
        k.id = renew(k.id, uid('clip'));
        for (const f of clipChains(k).flat()) {
          f.seedKey = f.seedKey ?? f.id;
          f.id = renew(f.id, makeInstance(f.type).id);
        }
        if (k.graph) renewGraph(k.graph, (old) => renew(old, uid('node')));
      }
    }
    for (const f of c.finalChain) {
      f.seedKey = f.seedKey ?? f.id;
      f.id = renew(f.id, makeInstance(f.type).id);
    }
    for (const t of c.audio) {
      t.id = renew(t.id, uid('atrk'));
      for (const k of t.clips) k.id = uid('aclip');
    }
    for (const t of c.automation) {
      t.id = uid('autotrk');
      for (const k of t.clips) {
        k.id = uid('auto');
        const tg = k.target as Record<string, string>;
        for (const key of ['effect', 'base', 'track']) if (tg[key]) tg[key] = ids.get(tg[key]) ?? tg[key];
        if (k.audio) k.audio.track = ids.get(k.audio.track) ?? k.audio.track;
      }
    }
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
    const [gone] = c.tracks.splice(index, 1);
    // A removed return takes its sends with it.
    if (gone.return) for (const t of c.tracks) COMMANDS['track.send'].apply(p, { track: t.id, to: gone.id, level: 0 });
  },
});
def({
  name: 'track.addReturn',
  description: 'Add a return track on top of a comp: it has no clips; it shows the tracks that send to it, at their send levels, through its own insert. Returns its id.',
  args: { comp: str('Comp id'), name: str('Name', true) },
  apply(p, a) {
    const c = comp(p, a.comp as string), n = c.tracks.filter((t) => t.return).length;
    const t = { ...newTrack((a.name as string) ?? `Return ${String.fromCharCode(65 + (n % 26))}`), return: true };
    c.tracks.unshift(t);
    return t.id;
  },
});
def({
  name: 'track.send',
  description: 'How much of a track goes to a return track in the same comp (0 to 1; 0 removes the send). A return hears every sender, above or below it, except a track above it that mixes from the tracks below, or another return above it.',
  args: { track: str('Track id'), to: str('Return track id'), level: num('Send level', false, 0, 1) },
  apply(p, a) {
    const { comp: c, track } = locateTrack(p, a.track as string);
    const ret = c.tracks.find((t) => t.id === a.to);
    if (track.id === a.to) throw new Error('A track can\'t send to itself.');
    const level = Math.round((a.level as number) * 1000) / 1000;
    if (level > 0) {
      if (!ret?.return) throw new Error('Sends go to a return track of the same comp (+ Return on the timeline).');
      (track.sends ??= {})[ret.id] = level;
    } else if (track.sends) {
      delete track.sends[a.to as string];
      if (!Object.keys(track.sends).length) delete track.sends;
    }
  },
});
def({
  name: 'track.set',
  description: 'Set a track\'s name, blend, opacity, mute, solo, lock or auto-select (ripple edits, inserts and the cut at the playhead on other tracks act on it too).',
  args: {
    track: str('Track id'), name: str('Name', true),
    blend: { type: 'enum', description: 'Blend mode onto the tracks below', options: TRACK_BLENDS, optional: true },
    opacity: num('Opacity 0–1', true, 0, 1), mute: bool('Muted', true), solo: bool('Soloed', true), locked: bool('Locked against edits', true),
    autoSelect: bool('Auto-select: follows ripple edits, inserts and the playhead cut made on other tracks', true),
  },
  apply(p, a) {
    const { track } = locateTrack(p, a.track as string);
    for (const k of ['name', 'blend', 'opacity', 'mute', 'solo', 'locked'] as const)
      if (a[k] !== undefined) (track as unknown as Record<string, unknown>)[k] = a[k];
    if (a.autoSelect !== undefined) { if (a.autoSelect) track.autoSelect = true; else delete track.autoSelect; }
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
  description: 'Add a mosh clip (a container: several sources, which can include {below:true}, a base mix and a chain) to a track. Length defaults to the first video or comp source, else to the end of the comp. Returns its id.',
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
    settle(p, track.clips, clip.id, c.fps);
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
    settle(p, dest.clips, clip.id, c.fps);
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
    settle(p, track.clips, clip.id, c.fps);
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
    // The hand-over to the next clip stays with the half that touches it.
    delete clip.transition;
    track.clips.push(second);
    track.clips.sort((x, y) => x.start - y.start);
    return second.id;
  },
});

/** Shift every source's in-point by `frames` comp frames (seconds for videos, frames for comps), never below 0. */
export function shiftIns(p: Project, sources: ClipSource[], frames: number, fps: number) {
  for (const s of sources) {
    if ('below' in s) continue;
    if ('media' in s) {
      const m = p.media.find((x) => x.id === s.media);
      if (m?.video) s.in = Math.max(0, Math.round(((s.in ?? 0) + frames / fps) * 1e6) / 1e6);
    } else if ('comp' in s) s.in = Math.max(0, (s.in ?? 0) + frames);
  }
}

// ---------- media clips, combine, break apart, duplicate, ripple ----------

/**
 * Make room at `start` on a track by pushing every clip at or after it right by `length` (the insert edit; a clip
 * spanning the point is split around it). The comp's auto-selected tracks make the same room.
 */
function pushRight(p: Project, c: Comp, track: Track, start: number, length: number) {
  openRange(track.clips, start, length, pictureOps(p, c.fps));
  rippleOthers(p, c, track.id, start, length);
}

/** Copy a clip with fresh ids; its effects keep their seed keys, so the copy looks the same. */
export function cloneClip(k: Clip): Clip {
  const c = structuredClone(k);
  c.id = uid('clip');
  c.chain = c.chain.map((fx) => ({ ...fx, id: makeInstance(fx.type).id, seedKey: fx.seedKey ?? fx.id }));
  if (c.graph) {
    for (const n of c.graph.nodes) if (n.chain) n.chain = n.chain.map((fx) => ({ ...fx, id: makeInstance(fx.type).id, seedKey: fx.seedKey ?? fx.id }));
    renewGraph(c.graph, () => uid('node'));
  }
  return c;
}

/** Give a graph's nodes fresh ids (node ids are automation targets, so they're unique project-wide). */
function renewGraph(g: Graph, next: (old: string) => string) {
  const ids = new Map(g.nodes.map((n) => [n.id, next(n.id)]));
  for (const n of g.nodes) n.id = ids.get(n.id)!;
  g.edges = g.edges.map((e) => ({ ...e, from: ids.get(e.from)!, to: ids.get(e.to)! }));
}

/** Comps grow (never shrink) to fit clips placed past their end, unless they're still one-frame stills. */
function growComp(c: Project['comps'][number], end: number) {
  if (c.frames > 1 && end > c.frames) setCompFrames(c, end);
}

def({
  name: 'clip.addMedia',
  description: 'Add a media clip: one media item or comp on a track, like a clip in an editor. Overwrites what it lands on, or with insert:true pushes later clips right. Length defaults to the media\'s length (stills: to the comp end). Returns its id.',
  args: {
    track: str('Track id'), start: int('First frame', false, 0), source: json('The source', '{media:id, in?:seconds} | {comp:id, in?:frames}'),
    length: int('Length in frames', true, 1), insert: bool('Insert (push later clips right) instead of overwriting', true),
  },
  apply(p, a) {
    const { comp: c, track } = locateTrack(p, a.track as string), s = a.source as ClipSource;
    if ('below' in s) throw new Error('Only mosh clips can take the tracks below.');
    checkSource(p, c.id, s);
    adoptVideoTiming(p, c.id, [s]);
    const start = a.start as number;
    const length = (a.length as number) ?? mediaLength(p, [s], c.fps) ?? Math.max(1, c.frames - start);
    if (a.insert) pushRight(p, c, track, start, length);
    const clip = newClip(start, length, [s], 'media');
    track.clips.push(clip);
    settle(p, track.clips, clip.id, c.fps);
    growComp(c, Math.max(start + length, ...track.clips.map((k) => k.start + k.length)));
    return clip.id;
  },
});
def({
  name: 'clip.combine',
  description: 'Combine clips of one comp into a single mosh clip spanning them all, on the top-most of their tracks. Their sources become its sources (in-points lined up), their chains are joined in order. Returns its id.',
  args: { clips: json('Clip ids', 'string[]') },
  apply(p, a) {
    const ids = a.clips as string[];
    if (!Array.isArray(ids) || !ids.length) throw new Error('clip.combine: give at least one clip.');
    const found = ids.map((id) => locateClip(p, id));
    const c = found[0].comp;
    if (found.some((f) => f.comp.id !== c.id)) throw new Error('Clips to combine must be in the same comp.');
    const start = Math.min(...found.map((f) => f.clip.start)), end = Math.max(...found.map((f) => f.clip.start + f.clip.length));
    const topIndex = Math.min(...found.map((f) => c.tracks.indexOf(f.track)));
    const sources: ClipSource[] = [], chain: EffectInstance[] = [];
    let base = found[0].clip.base;
    for (const f of found) {
      for (const s of f.clip.sources) {
        if ('below' in s) { sources.push(s); continue; }
        // Line content up with where it sat: a clip starting later shows its in-point earlier in the combined clip.
        const shift = f.clip.start - start;
        const copy = { ...s };
        if ('media' in copy && p.media.find((m) => m.id === copy.media)?.video) copy.in = Math.max(0, (copy.in ?? 0) - shift / c.fps);
        else if ('comp' in copy) copy.in = Math.max(0, (copy.in ?? 0) - shift);
        sources.push(copy);
      }
      if (f.clip.graph) throw new Error('Graph clips cannot be combined: turn them back into stacks first.');
      chain.push(...f.clip.chain);
      if (f.clip.kind === 'mosh') base = f.clip.base;
    }
    for (const f of found) f.track.clips = f.track.clips.filter((k) => k.id !== f.clip.id);
    const combined: Clip = { ...newClip(start, end - start, sources, 'mosh'), base, chain };
    const top = c.tracks[topIndex];
    top.clips.push(combined);
    settle(p, top.clips, combined.id, c.fps);
    return combined.id;
  },
});
def({
  name: 'clip.breakApart',
  description: 'Split a mosh clip into media clips, one per media or comp source, on the clip\'s track and new tracks below it. Its chain stays on the first. Returns the new clip ids.',
  args: { clip: str('Mosh clip id') },
  apply(p, a) {
    const { comp: c, track, clip, index } = locateClip(p, a.clip as string);
    if (clip.kind !== 'mosh') throw new Error('Only mosh clips can be broken apart.');
    const sources = clip.sources.filter((s) => !('below' in s));
    if (!sources.length) throw new Error('This mosh clip has no media or comp sources.');
    track.clips.splice(index, 1);
    const ids: string[] = [];
    let ti = c.tracks.indexOf(track);
    sources.forEach((s, i) => {
      let t = track;
      if (i > 0) {
        t = newTrack(`${track.name} ${i + 1}`);
        c.tracks.splice(++ti, 0, t);
      }
      const k = { ...newClip(clip.start, clip.length, [s], 'media'), chain: i === 0 ? clip.chain : [] };
      t.clips.push(k);
      settle(p, t.clips, k.id, c.fps);
      ids.push(k.id);
    });
    return ids;
  },
});
def({
  name: 'clip.convert',
  description: 'Turn a media clip into a mosh clip (keeping its source and chain), so it can take more sources and a base mix.',
  args: { clip: str('Clip id') },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string);
    if (clip.kind === 'mosh') return;
    clip.kind = 'mosh';
    clip.base = resolveParams(BASE_PARAMS, { mode: 'single', a: 0 });
  },
});
def({
  name: 'clip.duplicate',
  description: 'Copy a clip (fresh ids, same look) to a start frame and track, by default right after itself. Returns the new id.',
  args: { clip: str('Clip id'), start: int('First frame (default: after the clip)', true, 0), track: str('Track id (default: same track)', true) },
  apply(p, a) {
    const { comp: c, track, clip } = locateClip(p, a.clip as string);
    const dest = a.track ? locateTrack(p, a.track as string) : { comp: c, track };
    if (dest.comp.id !== c.id) throw new Error('Duplicate within the same comp; use clip.paste across comps.');
    const k = cloneClip(clip);
    k.start = (a.start as number) ?? clip.start + clip.length;
    dest.track.clips.push(k);
    settle(p, dest.track.clips, k.id, c.fps);
    growComp(c, k.start + k.length);
    return k.id;
  },
});
def({
  name: 'clip.paste',
  description: 'Paste a copied clip (its JSON) onto a track at a frame, with fresh ids. Sources must exist in this project and not loop. Returns the new id.',
  args: { track: str('Track id'), start: int('First frame', false, 0), clip: json('A clip, as copied', 'Clip'), insert: bool('Insert instead of overwrite', true) },
  apply(p, a) {
    const { comp: c, track } = locateTrack(p, a.track as string);
    const k = cloneClip(a.clip as Clip);
    for (const s of k.sources) checkSource(p, c.id, s);
    k.start = a.start as number;
    if (a.insert) pushRight(p, c, track, k.start, k.length);
    track.clips.push(k);
    settle(p, track.clips, k.id, c.fps);
    growComp(c, k.start + k.length);
    return k.id;
  },
});
def({
  name: 'clip.rippleDelete',
  description: 'Delete a clip and pull every later clip on its track left to close the gap. Auto-selected tracks lose the same frames.',
  args: { clip: str('Clip id') },
  apply(p, a) {
    const { comp: c, track, clip, index } = locateClip(p, a.clip as string);
    track.clips.splice(index, 1);
    for (const k of track.clips) if (k.start >= clip.start + clip.length) k.start -= clip.length;
    rippleOthers(p, c, track.id, clip.start + clip.length, -clip.length);
  },
});
def({
  name: 'gap.close',
  description: 'Close the empty gap on a track that contains a frame, pulling later clips left. Auto-selected tracks lose the same frames.',
  args: { track: str('Track id'), frame: int('A frame inside the gap', false, 0) },
  apply(p, a) {
    const { comp: c, track } = locateTrack(p, a.track as string), f = a.frame as number;
    if (track.clips.some((k) => f >= k.start && f < k.start + k.length)) throw new Error('There is no gap at that frame.');
    const before = Math.max(0, ...track.clips.filter((k) => k.start + k.length <= f).map((k) => k.start + k.length));
    const after = track.clips.filter((k) => k.start > f);
    if (!after.length) throw new Error('Nothing after the gap to close it.');
    const gap = Math.min(...after.map((k) => k.start)) - before;
    for (const k of after) k.start -= gap;
    rippleOthers(p, c, track.id, before + gap, -gap);
  },
});

// ---------- clip sources ----------

def({
  name: 'source.add',
  description: 'Add a source to a clip (a media item or another comp). Returns its index.',
  args: { clip: str('Clip id'), source: json('The source', '{media:id, in?:seconds} | {comp:id, in?:frames}'), index: int('Position', true, 0) },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string), s = a.source as ClipSource;
    if (clip.kind === 'media') throw new Error('A media clip has one source. Make it a mosh clip to add more.');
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
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string);
    if (clip.kind === 'media') throw new Error('A media clip needs its source. Delete the clip instead.');
    clip.sources.splice(a.index as number, 1);
  },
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
    if (a.source) {
      if (clip.kind === 'media' && 'below' in (a.source as ClipSource)) throw new Error('Only mosh clips can take the tracks below.');
      checkSource(p, c.id, a.source as ClipSource);
      clip.sources[i] = a.source as ClipSource;
    }
    if (a.in !== undefined) {
      const src = clip.sources[i];
      if ('below' in src) throw new Error('The tracks-below source has no in-point.');
      src.in = a.in as number;
    }
  },
});
def({
  name: 'resample.apply',
  description: 'Put a resampled media item into a clip: add it, replace all sources, or replace source 1.',
  args: { clip: str('Clip id'), media: str('Media id'), mode: { type: 'enum', description: 'How', options: ['add', 'replace', 'first'] } },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string), s = { media: a.media as string };
    // A media clip takes the resample as its source, or becomes a mosh clip to add it.
    if (clip.kind === 'media' && a.mode === 'add') clip.kind = 'mosh';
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
    // A graph's mix node takes the same command (its node id in place of a clip id).
    if (!a.clip || String(a.clip).startsWith('node_')) {
      const { node } = locateNode(p, a.clip as string);
      if (node.kind !== 'mix') throw new Error('Only mix nodes have a base mix.');
      node.base = resolveParams(BASE_PARAMS, { ...node.base, [a.key as string]: a.value });
      return;
    }
    const { clip } = locateClip(p, a.clip as string);
    // Every clip has a fit (where its source lands); only mosh clips have a mix.
    if (clip.kind === 'media' && !(FIT_KEYS as readonly string[]).includes(a.key as string)) throw new Error('Media clips have no base mix. Make it a mosh clip first.');
    clip.base = resolveParams(BASE_PARAMS, { ...clip.base, [a.key as string]: a.value });
  },
});
def({
  name: 'media.set',
  description: 'Edit a media item: its name, or (for a generator) its settings and size. A generator\'s hash follows its settings.',
  args: {
    media: str('Media id'), name: str('New name', true),
    generator: json('Generator settings to merge', '{ type?: string; params?: Record<string, unknown> }', true),
    width: int('New width (generators)', true, 1), height: int('New height (generators)', true, 1),
  },
  apply(p, a) {
    const m = p.media.find((x) => x.id === a.media);
    if (!m) throw new Error(`No media ${a.media}.`);
    if (a.name !== undefined) m.name = a.name as string;
    if (a.generator !== undefined || a.width !== undefined || a.height !== undefined) {
      if (!m.generator) throw new Error('Only generators (solid, gradient, text) have settings.');
      const g = (a.generator ?? {}) as Partial<GeneratorSpec>;
      m.generator = { ...m.generator, type: g.type ?? m.generator.type, params: { ...m.generator.params, ...(g.params ?? {}) } };
      if (a.width !== undefined) m.width = a.width as number;
      if (a.height !== undefined) m.height = a.height as number;
      m.hash = generatorHash(m.generator, m.width, m.height);
    }
  },
});
def({
  name: 'effect.add',
  description: 'Add an effect to a clip chain, a track insert ("track:<trackId>": every clip on the track passes through it) or a comp final chain ("final:<compId>"). Returns the instance id.',
  args: {
    target: str('Clip id, track:<trackId>, or final:<compId>'), type: { type: 'enum', description: 'Effect type', options: Object.keys(EFFECTS) },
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
  args: {
    effect: str('Effect instance id'), on: bool('Enabled', true),
    seedMode: json('Seed mode', '{kind:"fixed"} | {kind:"everyFrame"} | {kind:"everyN", n} | {kind:"everyBeat"} | {kind:"everyBar"} | {kind:"onset", track?} | {kind:"everyLoop"} (a fresh look on every pass of the clip\'s looping or ping-ponging source)', true),
  },
  apply(p, a) {
    const { fx } = locateEffect(p, a.effect as string);
    if (a.on !== undefined) fx.on = a.on as boolean;
    if (a.seedMode !== undefined) {
      const m = a.seedMode as SeedMode;
      if (!['fixed', 'everyFrame', 'everyN', 'everyBeat', 'everyBar', 'onset', 'everyLoop'].includes(m?.kind)) throw new Error('effect.set: bad seed mode.');
      fx.seedMode =
        m.kind === 'everyN' ? { kind: 'everyN', n: Math.max(1, Math.round(m.n)) }
        : m.kind === 'onset' ? (m.track ? { kind: 'onset', track: m.track } : { kind: 'onset' })
        : ({ kind: m.kind } as SeedMode);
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
  name: 'param.animate',
  description: 'Give a setting an LFO animator (sweeps it over time), change it, or remove it (lfo: null). Pass effect for an effect param, clip for a base-mix param, or media for a generator setting (comp time).',
  args: {
    effect: str('Effect instance id', true), clip: str('Clip id (base-mix params)', true), media: str('Generator media id', true), param: str('Param key'),
    lfo: json('Animator, merged over the current one or the defaults', '{shape?, rate?, sync?: "clip"|"beat"|"bar"|"second", min?, max?, phase?, chance?, from?, to?} | null'),
  },
  apply(p, a) {
    const key = a.param as string;
    let schema: Record<string, ParamDef>, owner: { anim?: Record<string, Lfo> }, field: 'anim' | 'baseAnim' = 'anim';
    if (a.effect) {
      const { fx } = locateEffect(p, a.effect as string);
      schema = EFFECTS[fx.type].params;
      owner = fx;
    } else if (a.clip) {
      schema = BASE_PARAMS as Record<string, ParamDef>;
      owner = (String(a.clip).startsWith('node_') ? locateNode(p, a.clip as string).node : locateClip(p, a.clip as string).clip) as unknown as { anim?: Record<string, Lfo> };
      field = 'baseAnim';
    } else if (a.media) {
      const m = p.media.find((x) => x.id === a.media);
      if (!m?.generator) throw new Error('Only generators (solid, gradient, text) have settings to animate.');
      schema = GENERATORS[m.generator.type]?.params ?? {};
      owner = m.generator;
    } else throw new Error('param.animate: pass effect, clip or media.');
    const d = schema[key];
    if (!d) throw new Error(`No param "${key}".`);
    if (!d.animatable || !['number', 'enum', 'bool'].includes(d.kind)) throw new Error(`"${d.label}" can't be animated.`);
    const bag = ((owner as Record<string, unknown>)[field] ?? {}) as Record<string, Lfo>;
    if (a.lfo === null) delete bag[key];
    else bag[key] = cleanLfo({ ...(bag[key] ?? defaultLfo()), ...(a.lfo as Partial<Lfo>) });
    if (Object.keys(bag).length) (owner as Record<string, unknown>)[field] = bag;
    else delete (owner as Record<string, unknown>)[field];
  },
});

/** Validate and clamp an animator. */
function cleanLfo(l: Lfo): Lfo {
  if (!LFO_SHAPES.includes(l.shape)) throw new Error(`Unknown LFO shape "${l.shape}".`);
  if (!LFO_SYNCS.includes(l.sync)) throw new Error(`Unknown LFO sync "${l.sync}".`);
  const u = (v: number, d: number) => (Number.isFinite(v) ? Math.max(0, Math.min(1, v)) : d);
  const rate = Number.isFinite(l.rate) ? Math.max(1 / 64, Math.min(64, l.rate)) : 1;
  return { shape: l.shape, rate, sync: l.sync, min: u(l.min, 0), max: u(l.max, 1), phase: u(l.phase, 0), chance: u(l.chance, 1), from: u(l.from, 0), to: u(l.to, 1) };
}

def({
  name: 'recipe.apply',
  description: 'Replace a clip\'s base mix and chain with a recipe (and set the comp background).',
  args: { clip: str('Clip id'), recipe: { type: 'enum', description: 'Recipe', options: Object.keys(RECIPES) } },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string);
    const s = applyRecipe(defaultStill(), a.recipe as string);
    if (clip.graph) throw new Error('Recipes replace the base mix and chain: turn the graph back into a stack first.');
    // Recipes are base mix + chain: a media clip becomes a mosh clip to take them.
    clip.kind = 'mosh';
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
    if (clip.graph) throw new Error('Presets replace the base mix and chain: turn the graph back into a stack first.');
    clip.kind = 'mosh';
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
  description: 'Add a marker at a frame, or a section (a marker with a length, shown as a band). Returns its id.',
  args: { frame: int('Frame', false, 0), name: str('Label', true), length: int('Section length in frames', true, 1), color: str('Section colour (a clip colour name)', true) },
  apply(p, a) {
    const sections = p.markers.filter((m) => m.length).length;
    const m: Marker = { id: uid('mk'), frame: a.frame as number, name: (a.name as string) ?? (a.length ? `Section ${sections + 1}` : `M${p.markers.length + 1}`) };
    if (a.length) m.length = a.length as number;
    if (a.color) m.color = a.color as string;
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
  description: 'Move, rename, resize or recolour a marker (length 0 makes a section a plain marker).',
  args: { marker: str('Marker id'), frame: int('Frame', true, 0), name: str('Label', true), length: int('Section length in frames (0: none)', true, 0), color: str('Colour name, or "none"', true) },
  apply(p, a) {
    const m = p.markers.find((x) => x.id === a.marker);
    if (!m) throw new Error(`No marker ${a.marker}.`);
    if (a.frame !== undefined) m.frame = a.frame as number;
    if (a.name !== undefined) m.name = a.name as string;
    if (a.length !== undefined) {
      if ((a.length as number) > 0) m.length = a.length as number;
      else delete m.length;
    }
    if (a.color !== undefined) {
      if (a.color && a.color !== 'none') m.color = a.color as string;
      else delete m.color;
    }
    p.markers.sort((x, y) => x.frame - y.frame);
  },
});

