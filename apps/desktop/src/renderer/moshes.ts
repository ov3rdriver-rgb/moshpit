// Codec datamosh as a clip operation: render a broken-codec version of a clip (or of a clip spliced into the next
// one) with the bundled ffmpeg, add it to the bin, and put it in the clip. Its params are recorded on the media.
import type { Clip, MediaItem } from '@moshpit/engine';
import { errMsg, prepareVideo, setStatus } from './controller';
import { registerVideo } from './media';
import { actions, currentComp, store } from './store';

/** The clip's video media and in-point, if its first source is a video. */
function videoOf(clip: Clip): { m: MediaItem; in: number } | null {
  const s = clip.sources[0], p = store.getState().project;
  if (!s || !('media' in s)) return null;
  const m = p.media.find((x) => x.id === s.media);
  return m?.video && m.path ? { m, in: s.in ?? 0 } : null;
}

/** The clip right after this one on its track, if it touches it and is a video. */
export function spliceTarget(clipId: string): Clip | null {
  const comp = currentComp(store.getState());
  for (const t of comp.tracks) {
    const a = t.clips.find((k) => k.id === clipId);
    if (!a) continue;
    const b = t.clips.find((k) => k.start === a.start + a.length);
    return b && videoOf(b) ? b : null;
  }
  return null;
}

export const canCodecMosh = (clip: Clip) => !!videoOf(clip);

/**
 * Drop keyframes in a clip (`splice` false: at the encoder's scene cuts and any markers inside the clip), or
 * splice the next clip's motion onto this clip's last picture (`splice` true).
 */
export async function codecMoshClip(clipId: string, splice: boolean, quality = 6) {
  const s = store.getState(), comp = currentComp(s);
  const a = comp.tracks.flatMap((t) => t.clips).find((k) => k.id === clipId), va = a && videoOf(a);
  if (!a || !va) return setStatus('Codec mosh needs a clip whose source is a video.', 'err');
  const b = splice ? spliceTarget(clipId) : null, vb = b && videoOf(b);
  if (splice && (!b || !vb)) return setStatus('Codec mosh into next needs a video clip right after this one on the track.', 'err');
  const fps = comp.fps, scale = Math.min(1, 1920 / Math.max(va.m.width, va.m.height)), even = (v: number) => Math.max(2, Math.round(v / 2) * 2);
  const pieces = [{ media: va.m.id, path: va.m.path!, in: va.in, duration: a.length / fps }];
  if (b && vb) pieces.push({ media: vb.m.id, path: vb.m.path!, in: vb.in, duration: b.length / fps });
  const cuts = splice ? undefined : s.project.markers.filter((k) => k.frame > a.start && k.frame < a.start + a.length).map((k) => (k.frame - a.start) / fps);
  setStatus(`Codec moshing ${va.m.name}${vb ? ` into ${vb.m.name}` : ''}…`, 'busy');
  try {
    const path = await window.moshpit.codecMosh(`mosh-${va.m.name}`, {
      pieces: pieces.map(({ path, in: i, duration }) => ({ path, in: i, duration })),
      width: even(va.m.width * scale), height: even(va.m.height * scale), fps, quality, cuts,
    });
    const [f] = await window.moshpit.readMedia([path]);
    if (f?.kind !== 'video') throw new Error('The moshed file could not be read.');
    const ref: MediaItem = {
      ...registerVideo(f), name: `${va.m.name} (mosh)`, origin: 'mosh',
      codecMosh: { pieces: pieces.map(({ media, in: i, duration }) => ({ media, in: i, duration })), quality, ...(cuts?.length ? { cuts } : {}) },
    };
    const key = `mosh:${ref.id}`;
    actions.run('media.add', { item: ref }, key);
    const end = a.start + a.length + (b ? b.length : 0);
    if (b) actions.run('clip.remove', { clip: b.id }, key);
    actions.run('clip.replace', { clip: a.id, source: { media: ref.id, in: 0 } }, key);
    if (b) actions.run('clip.trim', { clip: a.id, edge: 'end', frame: end }, key);
    actions.endGesture();
    prepareVideo(ref);
    setStatus(`Codec moshed ${ref.name}`);
  } catch (e) {
    setStatus('Codec mosh failed: ' + errMsg(e), 'err');
  }
}
