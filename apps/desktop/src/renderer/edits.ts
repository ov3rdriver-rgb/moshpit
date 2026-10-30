// Editor keyboard edits (as on DaVinci Resolve's Edit page): insert / overwrite / replace / place on top /
// append from the selected bin item, nudging, jumping between edit points, select-forward and enable/disable.
import { transitionTarget } from '@moshpit/engine';
import { placeMedia, setStatus, tryRun } from './controller';
import { seek } from './player';
import { actions, currentComp, store } from './store';

/** The track edits land on: the current track, else the top one. */
const currentTrack = () => {
  const s = store.getState(), comp = currentComp(s);
  return comp.tracks.find((t) => t.id === s.trackId) ?? comp.tracks[0];
};

const binItem = () => {
  const b = store.getState().binSel;
  if (!b) setStatus('Select an item in the Media bin first (click it), then use F9–F12.', 'err');
  return b;
};

/** F9 insert, F10 overwrite: the selected bin item at the playhead on the current track. */
export function editFromBin(mode: 'insert' | 'overwrite') {
  const b = binItem();
  if (b) placeMedia([b], currentTrack().id, store.getState().frame, mode === 'insert');
}

/** F11 replace: the selected bin item replaces the source of the clip under the playhead (keeping its length). */
export function replaceFromBin() {
  const b = binItem();
  if (!b) return;
  const s = store.getState(), clip = currentTrack().clips.find((k) => s.frame >= k.start && s.frame < k.start + k.length);
  if (!clip) return setStatus('Put the playhead over a clip on the current track to replace it.', 'err');
  tryRun('clip.replace', { clip: clip.id, source: b });
}

/** F12 place on top: on a new track above the current one, at the playhead. */
export function placeOnTop() {
  const b = binItem();
  if (!b) return;
  const s = store.getState(), comp = currentComp(s), key = `ontop:${Date.now()}`;
  const index = Math.max(0, comp.tracks.findIndex((t) => t.id === currentTrack().id));
  const track = actions.run<string>('track.add', { comp: comp.id, index }, key);
  placeMedia([b], track, s.frame, false, key);
  actions.endGesture();
  store.setState({ trackId: track });
}

/** Shift+F12 append: after the last clip on the current track. */
export function appendFromBin() {
  const b = binItem();
  if (!b) return;
  const t = currentTrack(), at = Math.max(0, ...t.clips.map((k) => k.start + k.length));
  placeMedia([b], t.id, at, false);
  seek(at);
}

/** , and . nudge the selected clips a frame (Shift: 5). */
export function nudge(frames: number) {
  const ids = store.getState().selected;
  if (ids.length) tryRun('clips.nudge', { clips: ids, frames });
}

/** Up/Down: jump to the previous or next edit point (any clip edge, marker, or the comp ends). */
export function jumpEdit(dir: -1 | 1) {
  const s = store.getState(), comp = currentComp(s);
  const points = new Set<number>([0, comp.frames - 1, ...s.project.markers.map((m) => m.frame)]);
  for (const t of [...comp.tracks, ...comp.audio, ...comp.automation]) for (const k of t.clips) points.add(k.start).add(k.start + k.length);
  const sorted = [...points].filter((f) => f >= 0 && f < comp.frames).sort((a, b) => a - b);
  const next = dir > 0 ? sorted.find((f) => f > s.frame) : sorted.reverse().find((f) => f < s.frame);
  if (next !== undefined) seek(next);
}

/** Y: select every clip at or after the playhead on the current track (Alt: on all tracks). */
export function selectForward(allTracks: boolean) {
  const s = store.getState(), comp = currentComp(s);
  const tracks = allTracks ? comp.tracks : [currentTrack()];
  const ids = tracks.flatMap((t) => t.clips.filter((k) => k.start + k.length > s.frame).map((k) => k.id));
  store.setState({ selected: ids, clipId: ids[0] ?? null, audioClipId: null, autoClipId: null });
  setStatus(`Selected ${ids.length} clip${ids.length === 1 ? '' : 's'} forward of the playhead`);
}

/** D: enable or disable the selected clips (one undo step). */
export function toggleEnabled() {
  const s = store.getState(), comp = currentComp(s);
  const clips = comp.tracks.flatMap((t) => t.clips).filter((k) => s.selected.includes(k.id));
  if (!clips.length) return;
  const disable = !clips.every((k) => k.disabled), key = `enable:${Date.now()}`;
  for (const k of clips) tryRun('clip.set', { clip: k.id, disabled: disable }, key);
  actions.endGesture();
}

/**
 * Ctrl+T: a transition on the selected clips' cuts (as in Resolve). Clips without one get a dissolve into the clip
 * that follows them; when every selected clip already has one, they are removed.
 */
export function toggleTransition() {
  const s = store.getState(), comp = currentComp(s);
  const picked = comp.tracks.flatMap((t) => t.clips.filter((k) => s.selected.includes(k.id)).map((k) => ({ track: t, clip: k })));
  if (!picked.length) return setStatus('Select a clip first.', 'err');
  const can = picked.filter(({ track, clip }) => transitionTarget(track, clip));
  if (!can.length) return setStatus('A transition needs a clip starting right where this one ends.', 'err');
  const add = can.some(({ clip }) => !clip.transition), key = `transition:${Date.now()}`;
  for (const { clip } of can) if (add ? !clip.transition : true) tryRun('clip.transition', { clip: clip.id, type: add ? 'dissolve' : 'none' }, key);
  actions.endGesture();
  setStatus(add ? 'Dissolve into the next clip: change it in the Clip tab under Transition.' : 'Transition removed.');
}

/** Shift+Z: zoom the timeline to fit the comp. */
export const zoomToFit = () => document.querySelector<HTMLButtonElement>('.tlbar button[title="Fit the comp in view"]')?.click();

/** The sound a picture clip could link to (or the picture a sound could): same media, overlapping, nearest start first. */
export function linkPartner(id: string): string | null {
  const comp = currentComp(store.getState());
  const pic = comp.tracks.flatMap((t) => t.clips).find((k) => k.id === id);
  const snd = comp.audio.flatMap((t) => t.clips).find((k) => k.id === id);
  const media = pic ? pic.sources.flatMap((x) => ('media' in x ? [x.media] : []))[0] : snd?.media;
  const me = pic ?? snd;
  if (!media || !me) return null;
  const overlaps = (k: { start: number; length: number }) => k.start < me.start + me.length && me.start < k.start + k.length;
  const pool = pic
    ? comp.audio.flatMap((t) => t.clips).filter((k) => k.media === media && !k.link && overlaps(k))
    : comp.tracks.flatMap((t) => t.clips).filter((k) => !k.link && k.sources.some((x) => 'media' in x && x.media === media) && overlaps(k));
  return pool.sort((a, b) => Math.abs(a.start - me.start) - Math.abs(b.start - me.start))[0]?.id ?? null;
}

/** Link or unlink the selected clip's picture and sound (Ctrl/Cmd+L, as in Premiere). */
export function toggleLink(id = store.getState().audioClipId ?? store.getState().selected[0]) {
  if (!id) return setStatus('Select a clip first.', 'err');
  const comp = currentComp(store.getState());
  const clip = [...comp.tracks.flatMap((t) => t.clips), ...comp.audio.flatMap((t) => t.clips)].find((k) => k.id === id);
  if (!clip) return;
  if (clip.link) {
    tryRun('clip.unlink', { clip: id });
    return setStatus('Unlinked: picture and sound now edit on their own.');
  }
  const other = linkPartner(id);
  if (!other) return setStatus('Nothing to link to: a picture links to its own sound where they overlap.', 'err');
  const audio = 'sources' in clip ? other : id, picture = 'sources' in clip ? id : other;
  tryRun('clip.link', { clip: picture, audio });
  setStatus('Linked: picture and sound move, trim, split and delete together.');
}
