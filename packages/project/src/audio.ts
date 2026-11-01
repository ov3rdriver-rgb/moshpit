// Audio tracks and clips: stems, mixes and videos' sound, placed in time. Same command layer as everything else.
import { transitionInto, transitionTarget, type AudioClip, type AudioTrack, type Comp } from '@moshpit/engine';
import { COMMANDS, type ArgSpec, type CommandDef } from './commands';
import { comp, uid, type Project } from './model';

const def = (d: CommandDef) => {
  COMMANDS[d.name] = d;
};
const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const int = (description: string, optional = false, min?: number): ArgSpec => ({ type: 'integer', description, optional, min });
const num = (description: string, optional = false, min?: number, max?: number): ArgSpec => ({ type: 'number', description, optional, min, max });
const bool = (description: string, optional = false): ArgSpec => ({ type: 'boolean', description, optional });

export const newAudioTrack = (name: string): AudioTrack => ({ id: uid('atrk'), name, gain: 1, mute: false, solo: false, clips: [] });

export function locateAudioTrack(p: Project, id: string) {
  for (const c of p.comps) {
    const i = c.audio.findIndex((t) => t.id === id);
    if (i >= 0) return { comp: c, track: c.audio[i], index: i };
  }
  throw new Error(`No audio track ${id}.`);
}

export function locateAudioClip(p: Project, id: string) {
  for (const c of p.comps)
    for (const t of c.audio) {
      const i = t.clips.findIndex((k) => k.id === id);
      if (i >= 0) return { comp: c, track: t, clip: t.clips[i], index: i };
    }
  throw new Error(`No audio clip ${id}.`);
}

/** Seconds of audio a media item has (an audio file, or a video with sound). */
export function audioDuration(p: Project, mediaId: string): number {
  const m = p.media.find((x) => x.id === mediaId);
  if (!m) throw new Error(`No media ${mediaId}.`);
  if (m.audio) return m.audio.duration;
  if (m.video?.hasAudio) return m.video.duration;
  throw new Error(`${m.name} has no audio.`);
}

/** Overwrite edit on an audio track: `keep` wins; what it covers goes, what it overlaps is trimmed or split. */
function settle(clips: AudioClip[], keep: string, fps: number) {
  const k = clips.find((c) => c.id === keep)!, end = k.start + k.length;
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    if (c.id === keep) continue;
    const ce = c.start + c.length;
    if (ce <= k.start || c.start >= end) continue;
    if (c.start >= k.start && ce <= end) clips.splice(i, 1);
    else if (c.start < k.start && ce > end) {
      clips.push({ ...c, id: uid('aclip'), start: end, length: ce - end, in: c.in + (end - c.start) / fps });
      c.length = k.start - c.start;
    } else if (c.start < k.start) c.length = k.start - c.start;
    else {
      c.in += (end - c.start) / fps;
      c.length = ce - end;
      c.start = end;
    }
  }
  clips.sort((a, b) => a.start - b.start);
}

def({
  name: 'audio.addTrack',
  description: 'Add an audio track to a comp (below the others). Returns its id.',
  args: { comp: str('Comp id'), name: str('Name', true) },
  apply(p, a) {
    const c = comp(p, a.comp as string), t = newAudioTrack((a.name as string) ?? `Audio ${c.audio.length + 1}`);
    c.audio.push(t);
    return t.id;
  },
});
def({
  name: 'audio.removeTrack',
  description: 'Remove an audio track and its clips.',
  args: { track: str('Audio track id') },
  apply(p, a) {
    const { comp: c, index } = locateAudioTrack(p, a.track as string);
    c.audio.splice(index, 1);
  },
});
def({
  name: 'audio.setTrack',
  description: 'Set an audio track\'s name, gain (linear, 1 = unchanged), mute, solo or auto-select (ripple edits, inserts and the cut at the playhead on other tracks act on it too).',
  args: {
    track: str('Audio track id'), name: str('Name', true), gain: num('Linear gain', true, 0, 4), mute: bool('Muted', true), solo: bool('Soloed', true),
    autoSelect: bool('Auto-select: follows ripple edits, inserts and the playhead cut made on other tracks', true),
  },
  apply(p, a) {
    const { track } = locateAudioTrack(p, a.track as string);
    for (const k of ['name', 'gain', 'mute', 'solo'] as const) if (a[k] !== undefined) (track as unknown as Record<string, unknown>)[k] = a[k];
    if (a.autoSelect !== undefined) { if (a.autoSelect) track.autoSelect = true; else delete track.autoSelect; }
  },
});
def({
  name: 'audio.addClip',
  description: 'Place audio (an audio file, or a video\'s sound) on an audio track. Length defaults to the rest of the audio. Overwrites what it lands on. Returns its id.',
  args: {
    track: str('Audio track id'), start: int('First comp frame', false, 0), media: str('Media id'),
    in: num('Seconds into the audio', true, 0), length: int('Length in frames', true, 1), gain: num('Linear gain', true, 0, 4),
  },
  apply(p, a) {
    const { comp: c, track } = locateAudioTrack(p, a.track as string);
    const dur = audioDuration(p, a.media as string), inS = (a.in as number) ?? 0;
    if (inS >= dur) throw new Error('The in-point is past the end of the audio.');
    const length = (a.length as number) ?? Math.max(1, Math.round((dur - inS) * c.fps));
    const clip: AudioClip = { id: uid('aclip'), start: a.start as number, length, media: a.media as string, in: inS, gain: (a.gain as number) ?? 1 };
    track.clips.push(clip);
    settle(track.clips, clip.id, c.fps);
    // A still comp takes the audio's length, so the music sets the timeline when you start with a song.
    if (c.frames <= 1) {
      c.frames = clip.start + clip.length;
      for (const t of c.tracks) for (const k of t.clips) if (k.start === 0 && k.length === 1) k.length = c.frames;
    }
    return clip.id;
  },
});
def({
  name: 'audio.moveClip',
  description: 'Move an audio clip to a start frame, optionally onto another audio track of the same comp.',
  args: { clip: str('Audio clip id'), start: int('New first frame', false, 0), track: str('Destination audio track id', true) },
  apply(p, a) {
    const { comp: c, track, clip, index } = locateAudioClip(p, a.clip as string);
    clip.start = a.start as number;
    let dest = track;
    if (a.track && a.track !== track.id) {
      const t = locateAudioTrack(p, a.track as string);
      if (t.comp.id !== c.id) throw new Error('Audio clips move between tracks of the same comp only.');
      track.clips.splice(index, 1);
      t.track.clips.push(clip);
      dest = t.track;
    }
    settle(dest.clips, clip.id, c.fps);
  },
});
def({
  name: 'audio.trimClip',
  description: 'Move an audio clip edge to a frame (trimming the start moves its in-point, so the sound stays in place).',
  args: { clip: str('Audio clip id'), edge: { type: 'enum', description: 'Which edge', options: ['start', 'end'] }, frame: int('Frame for the edge', false, 0) },
  apply(p, a) {
    const { comp: c, track, clip } = locateAudioClip(p, a.clip as string);
    const f = a.frame as number, end = clip.start + clip.length;
    if (a.edge === 'end') clip.length = Math.max(1, f - clip.start);
    else {
      const ns = Math.max(0, Math.min(f, end - 1)), d = ns - clip.start;
      clip.in = Math.max(0, clip.in + d / c.fps);
      clip.start = ns;
      clip.length = end - ns;
    }
    settle(track.clips, clip.id, c.fps);
  },
});
def({
  name: 'audio.splitClip',
  description: 'Split an audio clip at a comp frame. Returns the id of the second part.',
  args: { clip: str('Audio clip id'), frame: int('Comp frame', false, 0) },
  apply(p, a) {
    const { comp: c, track, clip } = locateAudioClip(p, a.clip as string), f = a.frame as number;
    if (f <= clip.start || f >= clip.start + clip.length) throw new Error('The split frame must be inside the clip.');
    // The fade-in stays with the first part, the fade-out goes with the second.
    const second: AudioClip = { ...clip, id: uid('aclip'), start: f, length: clip.start + clip.length - f, in: clip.in + (f - clip.start) / c.fps };
    delete second.fadeIn;
    delete clip.fadeOut;
    clip.length = f - clip.start;
    track.clips.push(second);
    track.clips.sort((x, y) => x.start - y.start);
    return second.id;
  },
});
def({
  name: 'audio.removeClip',
  description: 'Remove an audio clip.',
  args: { clip: str('Audio clip id') },
  apply(p, a) {
    const { track, index } = locateAudioClip(p, a.clip as string);
    track.clips.splice(index, 1);
  },
});
def({
  name: 'audio.setClip',
  description: 'Set an audio clip\'s gain (linear), in-point (seconds; slipping the sound under the clip), fades (frames from each end; 0 removes one), speed (tape-style, the pitch follows) or reverse. Speed and reverse also set a linked picture clip\'s.',
  args: {
    clip: str('Audio clip id'), gain: num('Linear gain', true, 0, 4), in: num('Seconds into the audio', true, 0),
    fadeIn: int('Fade-in length in frames', true, 0), fadeOut: int('Fade-out length in frames', true, 0),
    speed: num('Playback speed (1 is normal)', true, 0.05, 16), reverse: bool('Play backwards', true),
  },
  apply(p, a) {
    const { clip } = locateAudioClip(p, a.clip as string);
    if (a.gain !== undefined) clip.gain = a.gain as number;
    if (a.in !== undefined) clip.in = a.in as number;
    for (const k of ['fadeIn', 'fadeOut'] as const)
      if (a[k] !== undefined) {
        const v = Math.min(clip.length, Math.round(a[k] as number));
        if (v > 0) clip[k] = v;
        else delete clip[k];
      }
    if (a.speed !== undefined || a.reverse !== undefined) {
      setTime(clip, a);
      // The picture this is the sound of follows (they play as one).
      for (const k of linkedPictures(p, clip)) setTime(k, a);
    }
  },
});

/** Apply speed / reverse arguments to a picture or audio clip (defaults are left out of the file). */
export function setTime(clip: { speed?: number; reverse?: boolean }, a: Record<string, unknown>) {
  if (a.speed !== undefined) { if (a.speed === 1) delete clip.speed; else clip.speed = a.speed as number; }
  if (a.reverse !== undefined) { if (a.reverse) clip.reverse = true; else delete clip.reverse; }
}

/** The picture clips linked to an audio clip (its video), or the audio clips linked to a picture clip (its sound). */
export const linkedPictures = (p: Project, clip: { link?: string }) =>
  clip.link ? p.comps.flatMap((c) => c.tracks.flatMap((t) => t.clips)).filter((k) => k.link === clip.link) : [];
export const linkedSounds = (p: Project, clip: { link?: string }) =>
  clip.link ? p.comps.flatMap((c) => c.audio.flatMap((t) => t.clips)).filter((k) => k.link === clip.link) : [];

/**
 * The stretch of a media file an audio clip plays over clip seconds [from, to): where it starts in the file,
 * how many file seconds it covers (fewer when the file runs out), and the speed and direction to play it at.
 * Forward from the in-point at `speed`; reversed, it runs from the end of the file back towards the in-point,
 * as the picture does. Null when nothing of the file falls in the window.
 */
export function audioSpan(clip: Pick<AudioClip, 'in' | 'speed' | 'reverse'>, fileSeconds: number, from: number, to: number) {
  const speed = clip.speed && clip.speed > 0 ? clip.speed : 1, reverse = !!clip.reverse;
  const lo = Math.max(0, Math.min(clip.in, fileSeconds));
  let a: number, b: number;
  if (reverse) { a = Math.max(lo, fileSeconds - to * speed); b = Math.min(fileSeconds, fileSeconds - from * speed); }
  else { a = Math.min(fileSeconds, clip.in + from * speed); b = Math.min(fileSeconds, clip.in + to * speed); }
  if (b - a <= 1e-6) return null;
  // Reversed, the window may be cut short at the in-point: the sound then ends early, not late.
  return { start: a, duration: b - a, speed, reverse };
}

/** An audio clip's fades in seconds, each no longer than the clip (trimming can leave a fade longer than it). */
export function fadesOf(clip: AudioClip, fps: number) {
  const f = (n: number | undefined) => Math.min(clip.length, Math.max(0, n ?? 0)) / fps;
  return { fadeIn: f(clip.fadeIn), fadeOut: f(clip.fadeOut) };
}

/**
 * The fades an audio clip plays with, in seconds, and how far it plays on past its end (`tail`). Its own fades,
 * except across a transition on the picture clip it is linked to: there the sound crosses with the picture. The
 * outgoing sound plays on under the band for the transition's length, fading out over it, and the incoming sound
 * fades in over it; at that edge the crossfade stands in for the clip's own fade.
 */
export function audioFades(p: Project, c: Comp, clip: AudioClip) {
  const fps = c.fps;
  let { fadeIn, fadeOut } = fadesOf(clip, fps), tail = 0;
  for (const k of linkedPictures(p, clip)) {
    const track = c.tracks.find((t) => t.clips.includes(k));
    if (!track || k.disabled) continue;
    if (k.transition && transitionTarget(track, k) && clip.start + clip.length === k.start + k.length) {
      tail = k.transition.length / fps;
      fadeOut = tail;
    }
    const into = transitionInto(track, k);
    if (into && clip.start === k.start) fadeIn = into.t.length / fps;
  }
  return { fadeIn, fadeOut, tail };
}

/** Audio clips that sound (unmuted, solo-respecting tracks), with their effective gain. */
export function audibleClips(c: Project['comps'][number]) {
  const solo = c.audio.some((t) => t.solo);
  return c.audio
    .filter((t) => !t.mute && (!solo || t.solo))
    .flatMap((t) => t.clips.map((clip) => ({ clip, track: t, gain: t.gain * clip.gain })));
}
