// Editor-style trims and edits (as on DaVinci Resolve's Edit page): ripple trim, roll, slide, nudge, replace,
// clip enable and colour. Locked tracks refuse every edit.
import { CLIP_COLORS, MAX_TRANSITION, TRANSITION_DIRS, TRANSITION_TYPES, transitionDirected, type Clip, type ClipSource, type Track, type TransitionDir, type TransitionType } from '@moshpit/engine';
import { COMMANDS, type ArgSpec, type CommandDef } from './commands';
import { locateClip, locateTrack, newClip, type Project } from './model';
import { linkedSounds, setTime } from './audio';
import { rippleOthers } from './autoselect';
import { freezeSignature } from './freeze';

const def = (d: CommandDef) => {
  COMMANDS[d.name] = d;
};
const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const int = (description: string, optional = false, min?: number): ArgSpec => ({ type: 'integer', description, optional, min });
const bool = (description: string, optional = false): ArgSpec => ({ type: 'boolean', description, optional });
const num = (description: string, optional = false, min?: number, max?: number): ArgSpec => ({ type: 'number', description, optional, min, max });
const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });

/** Throw if a track is locked. */
export function assertUnlocked(track: Track) {
  if (track.locked) throw new Error(`${track.name} is locked.`);
}

/** Shift a clip's in-points by `frames` (seconds for videos, frames for comps). */
function shiftIns(p: Project, c: Clip, frames: number, fps: number) {
  for (const s of c.sources) {
    if ('below' in s) continue;
    if ('media' in s) {
      if (p.media.find((m) => m.id === s.media)?.video) s.in = Math.max(0, Math.round(((s.in ?? 0) + frames / fps) * 1e6) / 1e6);
    } else s.in = Math.max(0, (s.in ?? 0) + frames);
  }
}

const end = (c: Clip) => c.start + c.length;
/** The clip touching `c` on one side (no gap), if any. */
const neighbour = (t: Track, c: Clip, side: 'before' | 'after') =>
  t.clips.find((k) => k.id !== c.id && (side === 'after' ? k.start === end(c) : end(k) === c.start));

def({
  name: 'clip.rippleTrim',
  description: 'Trim a clip edge and ripple: later clips on the track move to close (or open) the difference, and auto-selected tracks lose or gain the same frames. Trimming the head keeps the clip\'s position and moves its in-points.',
  args: { clip: str('Clip id'), edge: { type: 'enum', description: 'Which edge', options: ['start', 'end'] }, frames: int('Frames to trim (positive shortens the clip)') },
  apply(p, a) {
    const { comp: c, track, clip } = locateClip(p, a.clip as string);
    assertUnlocked(track);
    const d = Math.max(-100000, Math.min(clip.length - 1, a.frames as number)), oldEnd = end(clip);
    if (a.edge === 'start') {
      // A negative trim extends the head into earlier content (in-points can't go below zero).
      shiftIns(p, clip, d, c.fps);
    }
    clip.length -= d;
    for (const k of track.clips) if (k.id !== clip.id && k.start >= oldEnd) k.start -= d;
    rippleOthers(p, c, track.id, oldEnd, -d);
  },
});
def({
  name: 'clip.roll',
  description: 'Roll the edit point between a clip and the clip touching it: one gets longer, the other shorter, nothing else moves.',
  args: { clip: str('Clip id'), edge: { type: 'enum', description: 'Which of its edit points', options: ['start', 'end'] }, frames: int('Frames to move the edit point (positive is later)') },
  apply(p, a) {
    const { comp: c, track, clip } = locateClip(p, a.clip as string);
    assertUnlocked(track);
    const left = a.edge === 'end' ? clip : neighbour(track, clip, 'before');
    const right = a.edge === 'end' ? neighbour(track, clip, 'after') : clip;
    if (!left || !right) throw new Error('There is no clip on the other side of that edit point to roll with.');
    const d = Math.max(1 - left.length, Math.min(right.length - 1, a.frames as number));
    left.length += d;
    right.start += d;
    right.length -= d;
    shiftIns(p, right, d, c.fps);
  },
});
def({
  name: 'clip.slide',
  description: 'Slide a clip between its neighbours: it moves, the clip before it gets longer or shorter to meet it, and the clip after it adjusts its head. Its own content stays the same.',
  args: { clip: str('Clip id'), frames: int('Frames to slide (positive is later)') },
  apply(p, a) {
    const { comp: c, track, clip } = locateClip(p, a.clip as string);
    assertUnlocked(track);
    const before = neighbour(track, clip, 'before'), after = neighbour(track, clip, 'after');
    let d = a.frames as number;
    if (before) d = Math.max(d, 1 - before.length);
    else d = Math.max(d, -clip.start);
    if (after) d = Math.min(d, after.length - 1);
    if (before) before.length += d;
    clip.start += d;
    if (after) {
      after.start += d;
      after.length -= d;
      shiftIns(p, after, d, c.fps);
    }
  },
});
def({
  name: 'clips.nudge',
  description: 'Move clips by a number of frames (they overwrite what they land on). Clips on locked tracks are skipped.',
  args: { clips: json('Clip ids', 'string[]'), frames: int('Frames (negative is earlier)') },
  apply(p, a) {
    const d = a.frames as number;
    for (const id of a.clips as string[]) {
      const { track, clip } = locateClip(p, id);
      if (track.locked) continue;
      clip.start = Math.max(0, clip.start + d);
    }
    // Overwrite: each moved clip wins where it lands, in the order given.
    for (const id of a.clips as string[]) {
      const { track } = locateClip(p, id);
      if (!track.locked) COMMANDS['clip.move'].apply(p, { clip: id, start: locateClip(p, id).clip.start });
    }
  },
});
def({
  name: 'clip.set',
  description: 'Enable or disable a clip (disabled clips don\'t render), set its label colour, or how it plays its sources: speed, reverse, and what happens past the source\'s end.',
  args: {
    clip: str('Clip id'), disabled: bool('Disabled', true), color: { type: 'enum', description: 'Label colour (or "none")', options: ['none', ...CLIP_COLORS], optional: true },
    speed: num('Playback speed (1 is normal)', true, 0.05, 16), reverse: bool('Play backwards', true),
    end: { type: 'enum', description: 'Past the source\'s end', options: ['hold', 'loop', 'ping-pong'], optional: true },
  },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string);
    if (a.disabled !== undefined) clip.disabled = (a.disabled as boolean) || undefined;
    if (a.color !== undefined) clip.color = a.color === 'none' ? undefined : (a.color as string);
    if (a.speed !== undefined || a.reverse !== undefined) {
      setTime(clip, a);
      // The clip's sound follows its picture (tape-style: the pitch moves with the speed).
      for (const k of linkedSounds(p, clip)) setTime(k, a);
    }
    if (a.end !== undefined) { if (a.end === 'hold') delete clip.end; else clip.end = a.end as Clip['end']; }
  },
});
def({
  name: 'clip.transition',
  description: 'Set or remove the transition from a clip into the clip that starts where it ends: rendered over that clip\'s first frames, with this one playing on underneath. Nothing shows without a clip right after.',
  args: {
    clip: str('Clip id'), type: { type: 'enum', description: 'Transition (or "none" to remove it)', options: ['none', ...TRANSITION_TYPES] },
    length: int('Frames, from the cut (default: the current length, else half a second)', true, 1),
    dir: { type: 'enum', description: 'Wipe and slit-scan: which way the edge travels', options: TRANSITION_DIRS, optional: true },
  },
  apply(p, a) {
    const { comp: c, clip } = locateClip(p, a.clip as string);
    if (a.type === 'none') {
      delete clip.transition;
      return;
    }
    const type = a.type as TransitionType;
    const length = Math.min(MAX_TRANSITION, Math.max(1, (a.length as number | undefined) ?? clip.transition?.length ?? Math.round(c.fps / 2)));
    const dir = ((a.dir as TransitionDir | undefined) ?? clip.transition?.dir);
    clip.transition = { type, length, ...(dir && dir !== 'right' && transitionDirected(type) ? { dir } : {}) };
  },
});
def({
  name: 'clip.replace',
  description: 'Replace a clip\'s (first) source, keeping its place, length and effects (Resolve\'s replace edit).',
  args: { clip: str('Clip id'), source: json('New source', '{media:id, in?} | {comp:id, in?}') },
  apply(p, a) {
    const { track, clip } = locateClip(p, a.clip as string);
    assertUnlocked(track);
    const s = a.source as ClipSource;
    if ('below' in s) throw new Error('Replace with a media item or comp.');
    if ('media' in s) {
      const m = p.media.find((x) => x.id === s.media);
      if (!m) throw new Error(`No media ${s.media}.`);
      if (m.audio && !m.video) throw new Error(`${m.name} is audio: put it on an audio track.`);
    }
    if (clip.sources.length) clip.sources[0] = s;
    else clip.sources.push(s);
  },
});

def({
  name: 'clip.take',
  description: 'Takes (seeds kept on a clip): pick a seed (it joins the takes), step to the next or previous take, forget one, or clear the clip back to the comp seed. Returns the seed the clip is on.',
  args: {
    clip: str('Clip id'), seed: int('Pick this seed for the clip (added to its takes)', true, 0), step: int('Cycle the takes: 1 is the next, -1 the previous', true),
    forget: int('Drop this seed from the takes', true, 0), clear: bool('Back to the comp seed (the takes stay)', true),
  },
  apply(p, a) {
    const { clip } = locateClip(p, a.clip as string);
    const takes = clip.takes ?? [];
    if (a.seed !== undefined) {
      const s = a.seed as number;
      if (!takes.includes(s)) takes.push(s);
      clip.takes = takes;
      clip.seed = s;
    } else if (a.step !== undefined) {
      if (!takes.length) throw new Error('This clip has no takes yet: audition some in Variations, or add one in the Clip tab.');
      const n = takes.length, step = a.step as number;
      // Off the list (on the comp seed), next is the first take and previous the last.
      const at = clip.seed === undefined ? -1 : takes.indexOf(clip.seed), from = at < 0 ? (step > 0 ? -1 : 0) : at;
      clip.seed = takes[(((from + step) % n) + n) % n];
    } else if (a.forget !== undefined) {
      clip.takes = takes.filter((s) => s !== a.forget);
      if (!clip.takes.length) delete clip.takes;
      if (clip.seed === a.forget) delete clip.seed;
    } else if (a.clear) delete clip.seed;
    else throw new Error('clip.take needs seed, step, forget or clear.');
    return clip.seed;
  },
});

def({
  name: 'track.freeze',
  description: 'Freeze a track: a rendered video of it (a media item already added) plays in place of its clips over comp frames [from, to), and edits to it are refused. Without media: unfreeze (the old video leaves the project).',
  args: { track: str('Track id'), media: str('The rendered video media item', true), from: int('First comp frame it covers', true, 0), to: int('One past the last frame it covers', true, 1) },
  apply(p, a) {
    const { comp: c, track } = locateTrack(p, a.track as string);
    const old = track.frozen?.media;
    if (a.media) {
      const m = p.media.find((x) => x.id === a.media);
      if (!m?.video) throw new Error('A freeze needs a video media item.');
      const from = (a.from as number) ?? 0;
      track.frozen = { media: m.id, from, to: (a.to as number) ?? from + Math.max(1, Math.round(m.video.duration * c.fps)) };
      track.frozen.sig = freezeSignature(p, track.id);
    } else delete track.frozen;
    if (old && old !== a.media) p.media = p.media.filter((m) => m.id !== old);
  },
});

def({
  name: 'track.flatten',
  description: 'Flatten a frozen track: its rendered video becomes the track\'s one clip (a media clip over the frozen span) and its old clips, transitions and insert go, since the video has them baked in. The video stays in the bin as a resample. Returns the new clip\'s id.',
  args: { track: str('Track id') },
  apply(p, a) {
    const { track } = locateTrack(p, a.track as string);
    const fz = track.frozen;
    if (!fz) throw new Error(`${track.name} isn't frozen: freeze it first (❄ on its header), then flatten.`);
    const m = p.media.find((x) => x.id === fz.media);
    if (!m?.video) throw new Error('The frozen video is missing.');
    m.origin = 'resample';
    m.name = `${track.name} (flattened)`;
    const clip = newClip(fz.from, Math.max(1, fz.to - fz.from), [{ media: m.id }], 'media');
    track.clips = [clip];
    delete track.chain;
    delete track.frozen;
    return clip.id;
  },
});

/** Picture-clip commands that edit a track and must respect its lock (clip id or track id argument). */
export const LOCKED_EDITS: Record<string, 'clip' | 'track' | 'clips'> = {
  'clip.move': 'clip', 'clip.trim': 'clip', 'clip.slip': 'clip', 'clip.split': 'clip', 'clip.remove': 'clip', 'clip.rippleDelete': 'clip',
  'clip.breakApart': 'clip', 'clip.duplicate': 'clip', 'clip.add': 'track', 'clip.addMedia': 'track', 'clip.paste': 'track', 'gap.close': 'track',
  'clip.combine': 'clips', 'clip.toGraph': 'clip', 'clip.toStack': 'clip', 'source.add': 'clip', 'source.remove': 'clip', 'source.set': 'clip', 'source.move': 'clip',
  'clip.transition': 'clip',
};

// Wrap those commands with the lock check (picture clips on a locked track can't be edited).
for (const [name, by] of Object.entries(LOCKED_EDITS)) {
  const d = COMMANDS[name];
  if (!d) continue;
  const apply = d.apply;
  d.apply = (p, a) => {
    if (by === 'clip') assertUnlocked(locateClip(p, a.clip as string).track);
    else if (by === 'clips') for (const id of a.clips as string[]) assertUnlocked(locateClip(p, id).track);
    else {
      const t = p.comps.flatMap((c) => c.tracks).find((x) => x.id === a.track);
      if (t) assertUnlocked(t);
    }
    return apply(p, a);
  };
}
