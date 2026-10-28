// Track groups: pre-compose. The chosen tracks move into a new nested comp, and one track with a comp clip takes
// their place; that clip's chain is the group's chain, on top of everything inside. Ungroup puts them back.
import { compSize, type Clip, type Track } from '@moshpit/engine';
import { AFTER, COMMANDS, type ArgSpec } from './commands';
import { comp, locateClip, locateTrack, newClip, newComp, newTrack, uid, type Project } from './model';

const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
const json = (description: string, shape: string, optional = false): ArgSpec => ({ type: 'json', description, shape, optional });

/** The group clip of a track, if the track is one: a single comp-clip whose comp nothing else uses. */
export function groupOf(p: Project, clipId: string): { clip: Clip; inner: string } | null {
  const { clip } = locateClip(p, clipId);
  const s = clip.sources.length === 1 ? clip.sources[0] : null;
  if (!s || !('comp' in s) || s.comp === p.mainComp) return null;
  const uses = p.comps.reduce((n, c) => n + c.tracks.reduce((m, t) => m + t.clips.filter((k) => k.sources.some((x) => 'comp' in x && x.comp === s.comp)).length, 0), 0);
  return uses === 1 ? { clip, inner: s.comp } : null;
}

COMMANDS['track.group'] = {
  name: 'track.group',
  description: 'Group tracks: they move into a new comp, and a track with a clip of that comp takes their place (its chain runs on top of the group). Returns the clip id.',
  args: { comp: str('Comp id'), tracks: json('Track ids to group', 'string[]'), name: str('Group name', true) },
  apply(p, a) {
    const c = comp(p, a.comp as string), ids = a.tracks as string[];
    const picked = c.tracks.filter((t) => ids.includes(t.id));
    if (!picked.length) throw new Error('Pick at least one track to group.');
    const top = c.tracks.findIndex((t) => ids.includes(t.id));
    // The inner comp is the parent's twin in size, rate and length, so frame numbers mean the same inside.
    const groups = p.comps.filter((x) => /^Group \d+$/.test(x.name)).length;
    const [W, H] = compSize(p, c);
    const inner = newComp((a.name as string) ?? `Group ${groups + 1}`, {
      group: true, fps: c.fps, frames: c.frames, longSide: c.longSide, aspect: `${W}:${H}`, background: 'transparent', seed: c.seed, tracks: picked,
    });
    p.comps.push(inner);
    c.tracks = c.tracks.filter((t) => !ids.includes(t.id));
    // The group clip spans the whole comp: the group is the track, its tracks show beneath it.
    const clip = newClip(0, c.frames, [{ comp: inner.id, in: 0 }]);
    const track: Track = newTrack(inner.name, [clip]);
    c.tracks.splice(top, 0, track);
    return clip.id;
  },
};

COMMANDS['track.ungroup'] = {
  name: 'track.ungroup',
  description: 'Ungroup a group clip: its tracks come back in its place and its comp goes (its chain is dropped). Returns the track ids.',
  args: { clip: str('Group clip id') },
  apply(p, a) {
    const g = groupOf(p, a.clip as string);
    if (!g) throw new Error('Only a group (a clip of a comp nothing else uses) can be ungrouped.');
    const { comp: c, track, index } = locateTrack(p, locateClip(p, g.clip.id).track.id);
    const inner = comp(p, g.inner), shift = g.clip.start - (('in' in g.clip.sources[0] && g.clip.sources[0].in) || 0);
    // The group clip may have moved since: its tracks move with it.
    for (const t of inner.tracks) for (const k of t.clips) k.start = Math.max(0, k.start + shift);
    c.tracks.splice(index, 1, ...inner.tracks.map((t) => ({ ...t, id: uid('trk') })));
    if (track.clips.length > 1) c.tracks.splice(index + inner.tracks.length, 0, { ...track, clips: track.clips.filter((k) => k.id !== g.clip.id) });
    p.comps = p.comps.filter((x) => x.id !== inner.id);
    return c.tracks.slice(index, index + inner.tracks.length).map((t) => t.id);
  },
};

/** A comp's group comps (those its clips hold). */
export const groupComps = (p: Project, c: { tracks: Track[] }) =>
  c.tracks.flatMap((t) => t.clips).flatMap((k) => (groupOf(p, k.id) ? [p.comps.find((x) => x.id === (k.sources[0] as { comp: string }).comp)!] : [])).filter((g) => g?.group);

// Group comps stay twins of the comp that holds them: a change of rate, length, size or background follows.
AFTER.push((_before, after, name) => {
  if (name !== 'comp.set') return;
  for (const c of after.comps)
    for (const g of groupComps(after, c)) {
      const [W, H] = compSize(after, c);
      Object.assign(g, { fps: c.fps, frames: c.frames, longSide: c.longSide, aspect: `${W}:${H}`, background: 'transparent' });
      for (const t of c.tracks) for (const k of t.clips) if (k.sources[0] && 'comp' in k.sources[0] && k.sources[0].comp === g.id) Object.assign(k, { start: 0, length: c.frames });
    }
});
