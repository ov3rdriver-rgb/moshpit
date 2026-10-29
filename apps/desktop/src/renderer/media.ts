// Encoded media bytes by content hash. Pixels never enter the store; the store holds MediaRefs.
import type { PickedFile } from '../shared/api';
import { drawGenerator, type Ctx2D, type MediaItem as MediaRef, type MediaOrigin } from '@moshpit/engine';
import type { RenderPool } from './render/pool';

const bytesByHash = new Map<string, Uint8Array>();
const urlByHash = new Map<string, string>();
let pool: RenderPool | null = null;

export function attachPool(p: RenderPool) {
  pool = p;
  for (const [h, b] of bytesByHash) p.addMedia(h, b);
}

export async function sha256(bytes: Uint8Array): Promise<string> {
  const d = await crypto.subtle.digest('SHA-256', bytes as BufferSource);
  return [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

const mimeOf = (b: Uint8Array) =>
  b[0] === 0x89
    ? 'image/png'
    : b[0] === 0xff
      ? 'image/jpeg'
      : b[0] === 0x47
        ? 'image/gif'
        : b[0] === 0x52
          ? 'image/webp'
          : b[0] === 0x42
            ? 'image/bmp'
            : '';

export const mediaBytes = (hash: string) => bytesByHash.get(hash);
export const hasMedia = (hash: string) => bytesByHash.has(hash);

/** A displayable URL for thumbnails. */
export function mediaUrl(hash: string): string {
  let u = urlByHash.get(hash);
  if (!u) {
    const b = bytesByHash.get(hash);
    if (!b) return '';
    u = URL.createObjectURL(new Blob([b as BlobPart], { type: mimeOf(b) }));
    urlByHash.set(hash, u);
  }
  return u;
}

let refCount = 0;
export const newMediaId = () => `m_${Date.now().toString(36)}${(++refCount).toString(36)}`;

/** Register encoded image bytes. Throws when the bytes aren't a decodable image. */
export async function registerMedia(
  bytes: Uint8Array,
  name: string,
  origin: MediaOrigin,
  path?: string,
): Promise<MediaRef> {
  const bm = await createImageBitmap(new Blob([bytes as BlobPart]));
  const { width, height } = bm;
  bm.close();
  const hash = await sha256(bytes);
  if (!bytesByHash.has(hash)) {
    bytesByHash.set(hash, bytes);
    pool?.addMedia(hash, bytes);
  }
  return { id: newMediaId(), name, hash, width, height, origin, ...(path ? { path } : {}) };
}

/** Videos stay on disk; main probes them. `available` tracks which video hashes are linked this session. */
const videos = new Set<string>();
export const isAvailable = (ref: MediaRef) => (ref.generator ? true : ref.video || ref.audio ? videos.has(ref.hash) : bytesByHash.has(ref.hash));

/** A thumbnail URL for a picture: its bytes, or a generator drawn small (cached by hash). */
export function thumbUrl(m: MediaRef): string {
  if (!m.generator) return mediaUrl(m.hash);
  let u = urlByHash.get(m.hash);
  if (!u) {
    const sc = 192 / Math.max(m.width, m.height), c = document.createElement('canvas');
    c.width = Math.max(1, Math.round(m.width * sc));
    c.height = Math.max(1, Math.round(m.height * sc));
    drawGenerator(c.getContext('2d')! as unknown as Ctx2D, c.width, c.height, m.generator);
    u = c.toDataURL();
    urlByHash.set(m.hash, u);
  }
  return u;
}
/** Mark a video-like media hash linked (or not) this session: live cameras come and go. */
export const setLinked = (hash: string, on: boolean) => void (on ? videos.add(hash) : videos.delete(hash));

/** Audio files (songs, stems) stay on disk too. */
export function registerAudio(f: Extract<PickedFile, { kind: 'audio' }>): MediaRef {
  const { info, hash } = f.probe;
  videos.add(hash);
  return {
    id: newMediaId(), name: f.name, hash, width: 0, height: 0, origin: 'file', path: f.path,
    audio: { duration: info.duration, sampleRate: info.sampleRate, channels: info.channels },
  };
}

export function registerVideo(f: Extract<PickedFile, { kind: 'video' }>): MediaRef {
  const { info, hash } = f.probe;
  videos.add(hash);
  return {
    id: newMediaId(), name: f.name, hash, width: info.width, height: info.height, origin: 'file', path: f.path,
    video: { fps: info.fps, duration: info.duration, frames: info.frames, hasAudio: info.hasAudio },
  };
}

export async function filesToMedia(files: (PickedFile | { kind: 'image'; name: string; bytes: Uint8Array; path?: string })[]) {
  const refs: MediaRef[] = [],
    failed: string[] = [];
  for (const f of files) {
    try {
      refs.push(
        f.kind === 'video' ? registerVideo(f) : f.kind === 'audio' ? registerAudio(f) : await registerMedia(f.bytes, f.name, 'file', f.path || undefined),
      );
    } catch {
      failed.push(f.name);
    }
  }
  return { refs, failed };
}

export async function canvasPng(c: HTMLCanvasElement) {
  const blob = await new Promise<Blob>((r, j) =>
    c.toBlob((b) => (b ? r(b) : j(new Error('encode failed'))), 'image/png'),
  );
  return new Uint8Array(await blob.arrayBuffer());
}
