import type { ClipSource } from '@moshpit/engine';
import type { Project } from '@moshpit/project';

/** A short label for a clip source. */
export function sourceName(p: Project, s: ClipSource): string {
  if ('below' in s) return 'tracks below';
  if ('media' in s) return p.media.find((m) => m.id === s.media)?.name ?? 'missing media';
  return `comp: ${p.comps.find((c) => c.id === s.comp)?.name ?? 'missing'}`;
}

/** A source's in-point, or undefined for sources that have none (tracks below). */
export const inPoint = (s: ClipSource) => ('below' in s ? undefined : s.in);

/** The drag-and-drop type for bin items (a media id or comp id). */
export const BIN_MIME = 'application/x-moshpit-source';
