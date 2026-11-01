// Auto-select (DaVinci Resolve's track-header toggle): a ripple edit made on one track also acts on every other
// auto-selected track of the comp, picture and sound alike, so they stay in sync. Opening a range (an insert, a
// ripple trim that extends a clip) pushes their later clips right; closing one (a ripple delete, a ripple trim
// that shortens, closing a gap) removes those frames from them: what lies inside goes, what spans them is cut
// around them, what follows moves left. Locked and frozen tracks never follow. Automation lanes don't move:
// clip envelopes follow their clips (envelopes.ts), track automation stays absolute.
import type { AudioClip, Clip, Comp } from '@moshpit/engine';
import { cloneClip, shiftIns } from './commands';
import { uid, type Project } from './model';

type Span = { start: number; length: number };
interface Ops<C extends Span> {
  /** Move a clip's in-points later by `frames` (its content continues where it was). */
  ins(c: C, frames: number): void;
  /** A copy of the clip with a fresh id. */
  copy(c: C): C;
}

/** Open a gap of `len` frames at `at`: clips at or after it move right, one spanning it is split around it (the insert edit). */
export function openRange<C extends Span>(clips: C[], at: number, len: number, ops: Ops<C>) {
  if (len <= 0) return;
  const tails: C[] = [];
  for (const k of clips) {
    if (k.start >= at) k.start += len;
    else if (k.start + k.length > at) {
      const tail = ops.copy(k);
      ops.ins(tail, at - k.start);
      tail.start = at + len;
      tail.length = k.start + k.length - at;
      k.length = at - k.start;
      tails.push(tail);
    }
  }
  clips.push(...tails);
  clips.sort((x, y) => x.start - y.start);
}

/**
 * Remove the frames [a, b) from a track (the ripple delete of a range): clips inside go, clips overlapping an edge
 * are trimmed to it, a clip spanning the whole range is cut around it (its tail closes up to its head), and
 * everything after moves left by the range's length.
 */
export function closeRange<C extends Span>(clips: C[], a: number, b: number, ops: Ops<C>) {
  const d = b - a;
  if (d <= 0) return;
  const tails: C[] = [];
  for (let i = clips.length - 1; i >= 0; i--) {
    const k = clips[i], e = k.start + k.length;
    if (e <= a) continue;
    if (k.start >= b) k.start -= d;
    else if (k.start >= a && e <= b) clips.splice(i, 1);
    else if (k.start < a && e > b) {
      const tail = ops.copy(k);
      ops.ins(tail, b - k.start);
      tail.start = a;
      tail.length = e - b;
      k.length = a - k.start;
      tails.push(tail);
    } else if (k.start < a) k.length = a - k.start;
    else {
      ops.ins(k, b - k.start);
      k.length = e - b;
      k.start = a;
    }
  }
  clips.push(...tails);
  clips.sort((x, y) => x.start - y.start);
}

/** Picture clips: in-points live on the sources (seconds for videos, frames for comps). */
export const pictureOps = (p: Project, fps: number): Ops<Clip> => ({ ins: (c, f) => shiftIns(p, c.sources, f, fps), copy: cloneClip });
/** Sound clips: the in-point is seconds into the audio; a cut-off tail starts without the fade-in. */
export const soundOps = (fps: number): Ops<AudioClip> => ({
  ins: (c, f) => { c.in = Math.max(0, c.in + f / fps); },
  copy: (c) => { const k = { ...c, id: uid('aclip') }; delete k.fadeIn; return k; },
});

/**
 * Ripple the other auto-selected tracks of a comp the way the edited track (`except`) just rippled: `delta` > 0
 * opens that many frames at `from`, `delta` < 0 closes the frames [from + delta, from).
 */
export function rippleOthers(p: Project, c: Comp, except: string, from: number, delta: number) {
  if (!delta) return;
  const pic = pictureOps(p, c.fps), snd = soundOps(c.fps);
  for (const t of c.tracks) {
    if (t.id === except || !t.autoSelect || t.locked || t.frozen || t.return) continue;
    if (delta > 0) openRange(t.clips, from, delta, pic);
    else closeRange(t.clips, from + delta, from, pic);
  }
  for (const t of c.audio) {
    if (t.id === except || !t.autoSelect) continue;
    if (delta > 0) openRange(t.clips, from, delta, snd);
    else closeRange(t.clips, from + delta, from, snd);
  }
}
