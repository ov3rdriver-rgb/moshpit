// Linked clips: a video's picture and its sound share a `link` id, so moving, trimming, splitting and deleting one
// does the same to the other (as in Premiere and Resolve). Every command runs through syncLinks afterwards.
import { AFTER, COMMANDS, type ArgSpec } from './commands';
import { uid, type Project } from './model';

type Member = { id: string; audio: boolean; start: number; end: number };

/** Every linked clip in the project (picture and sound), by link id. */
function linked(p: Project) {
  const out = new Map<string, Member[]>();
  for (const c of p.comps) {
    const add = (k: { id: string; start: number; length: number; link?: string }, audio: boolean) => {
      if (!k.link) return;
      const g = out.get(k.link) ?? [];
      g.push({ id: k.id, audio, start: k.start, end: k.start + k.length });
      out.set(k.link, g);
    };
    for (const t of c.tracks) for (const k of t.clips) add(k, false);
    for (const t of c.audio) for (const k of t.clips) add(k, true);
  }
  return out;
}

function setLink(p: Project, id: string, link: string | undefined) {
  for (const c of p.comps) {
    for (const k of [...c.tracks.flatMap((t) => t.clips), ...c.audio.flatMap((t) => t.clips)]) {
      if (k.id !== id) continue;
      if (link) k.link = link;
      else delete k.link;
    }
  }
}

const run = (p: Project, name: string, args: Record<string, unknown>) => COMMANDS[name].apply(p, args);
const REMOVES = new Set(['clip.remove', 'audio.removeClip', 'clip.rippleDelete']);
const SPLITS = new Set(['clip.split', 'audio.splitClip']);

/** After a command: make each link group's untouched members follow the member it changed. */
export function syncLinks(before: Project, after: Project, name: string) {
  const was = linked(before);
  if (!was.size) return;
  const now = linked(after);
  for (const [link, members] of was) {
    const cur = new Map((now.get(link) ?? []).map((m) => [m.id, m]));
    const kept = members.filter((m) => cur.has(m.id));
    if (kept.length < members.length) {
      // A deliberate delete takes the partners with it; anything else (an overwrite) just leaves them.
      if (REMOVES.has(name)) for (const m of kept) run(after, m.audio ? 'audio.removeClip' : 'clip.remove', { clip: m.id });
      continue;
    }
    const added = [...cur.values()].filter((m) => !members.some((x) => x.id === m.id));
    if (added.length) {
      if (SPLITS.has(name)) {
        // Split the partners at the same frame; the second halves get a link of their own.
        const f = added[0].start, second = uid('link');
        for (const m of added) setLink(after, m.id, second);
        for (const m of kept) {
          const c = cur.get(m.id)!;
          if (f > c.start && f < c.end) setLink(after, run(after, m.audio ? 'audio.splitClip' : 'clip.split', { clip: m.id, frame: f }) as string, second);
        }
      } else for (const m of added) setLink(after, m.id, undefined); // a copy is a clip of its own
      continue;
    }
    const lead = kept.find((m) => cur.get(m.id)!.start !== m.start || cur.get(m.id)!.end !== m.end);
    if (!lead) continue;
    const ds = cur.get(lead.id)!.start - lead.start, de = cur.get(lead.id)!.end - lead.end;
    for (const m of kept) {
      const c = cur.get(m.id)!;
      if (m === lead || c.start !== m.start || c.end !== m.end) continue;
      if (ds === de) run(after, m.audio ? 'audio.moveClip' : 'clip.move', { clip: m.id, start: Math.max(0, m.start + ds) });
      else {
        const trim = m.audio ? 'audio.trimClip' : 'clip.trim';
        if (ds) run(after, trim, { clip: m.id, edge: 'start', frame: Math.max(0, m.start + ds) });
        if (de) run(after, trim, { clip: m.id, edge: 'end', frame: Math.max(m.start + ds + 1, m.end + de) });
      }
    }
  }
}
AFTER.push(syncLinks);

const str = (description: string, optional = false): ArgSpec => ({ type: 'string', description, optional });
COMMANDS['clip.link'] = {
  name: 'clip.link',
  description: 'Link a media clip and an audio clip (a picture and its sound): moving, trimming, splitting or deleting one does the other.',
  args: { clip: str('Media clip id'), audio: str('Audio clip id') },
  apply(p, a) {
    const link = uid('link');
    setLink(p, a.clip as string, link);
    setLink(p, a.audio as string, link);
  },
};
COMMANDS['clip.unlink'] = {
  name: 'clip.unlink',
  description: 'Unlink a clip from its picture or sound, so each edits on its own.',
  args: { clip: str('Media or audio clip id') },
  apply(p, a) {
    for (const [, members] of linked(p)) if (members.some((m) => m.id === a.clip)) for (const m of members) setLink(p, m.id, undefined);
  },
};
