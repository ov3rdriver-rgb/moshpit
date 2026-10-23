// Encoded media bytes by content hash. Pixels never enter the store; the store holds MediaRefs.
import { mulberry32 } from '@moshpit/engine';
import type { PickedFile } from '../shared/api';
import type { MediaItem as MediaRef, MediaOrigin } from '@moshpit/engine';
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
export const isAvailable = (ref: MediaRef) => (ref.video || ref.audio ? videos.has(ref.hash) : bytesByHash.has(ref.hash));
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

async function canvasPng(c: HTMLCanvasElement) {
  const blob = await new Promise<Blob>((r, j) =>
    c.toBlob((b) => (b ? r(b) : j(new Error('encode failed'))), 'image/png'),
  );
  return new Uint8Array(await blob.arrayBuffer());
}

/** The prototype's generated sample images, so a new project has something to chew on. */
export async function makeSamples(): Promise<MediaRef[]> {
  const mk = (W: number, H: number) => {
    const c = document.createElement('canvas');
    c.width = W;
    c.height = H;
    return [c, c.getContext('2d')!] as const;
  };
  const out: [string, HTMLCanvasElement][] = [];
  {
    const W = 900,
      H = 1125,
      [c, x] = mk(W, H);
    const g = x.createLinearGradient(0, 0, W, H);
    g.addColorStop(0, '#0f6c74');
    g.addColorStop(1, '#08262e');
    x.fillStyle = g;
    x.fillRect(0, 0, W, H);
    x.fillStyle = 'rgba(62,224,255,.18)';
    for (let i = 0; i < 9; i++) x.fillRect(0, i * 130 + 40, W, 26);
    x.fillStyle = '#1b1b26';
    x.beginPath();
    x.ellipse(W / 2, H * 1.02, W * 0.48, H * 0.3, 0, 0, Math.PI * 2);
    x.fill();
    x.fillStyle = '#d9a283';
    x.fillRect(W / 2 - 70, H * 0.6, 140, 170);
    x.fillStyle = '#2a1a16';
    x.beginPath();
    x.ellipse(W / 2, H * 0.37, W * 0.25, H * 0.25, 0, Math.PI, 0);
    x.fill();
    x.fillStyle = '#e0ac8a';
    x.beginPath();
    x.ellipse(W / 2, H * 0.43, W * 0.2, H * 0.2, 0, 0, Math.PI * 2);
    x.fill();
    x.fillStyle = '#2a1a16';
    x.beginPath();
    x.ellipse(W / 2, H * 0.27, W * 0.21, H * 0.07, 0, 0, Math.PI * 2);
    x.fill();
    x.fillStyle = '#1d1416';
    x.beginPath();
    x.ellipse(W / 2 - 62, H * 0.42, 20, 11, 0, 0, Math.PI * 2);
    x.ellipse(W / 2 + 62, H * 0.42, 20, 11, 0, 0, Math.PI * 2);
    x.fill();
    x.strokeStyle = '#9a4a4a';
    x.lineWidth = 8;
    x.lineCap = 'round';
    x.beginPath();
    x.moveTo(W / 2 - 45, H * 0.53);
    x.quadraticCurveTo(W / 2, H * 0.555, W / 2 + 45, H * 0.53);
    x.stroke();
    out.push(['sample-portrait', c]);
  }
  {
    const W = 1200,
      H = 900,
      [c, x] = mk(W, H);
    const g = x.createLinearGradient(0, 0, 0, H * 0.62);
    g.addColorStop(0, '#13163a');
    g.addColorStop(0.5, '#7a2d8f');
    g.addColorStop(1, '#ff8a5b');
    x.fillStyle = g;
    x.fillRect(0, 0, W, H);
    const sg = x.createLinearGradient(0, H * 0.18, 0, H * 0.6);
    sg.addColorStop(0, '#ffe46b');
    sg.addColorStop(1, '#ff3d7f');
    x.fillStyle = sg;
    x.beginPath();
    x.arc(W / 2, H * 0.48, H * 0.27, 0, Math.PI * 2);
    x.fill();
    x.fillStyle = '#7a2d8f';
    for (let i = 0; i < 7; i++) {
      const y = H * 0.42 + i * i * 4.2 + i * 6;
      x.fillRect(0, y, W, 2 + i * 1.6);
    }
    x.fillStyle = '#0b0c22';
    x.fillRect(0, H * 0.62, W, H * 0.38);
    x.strokeStyle = '#ff45d6';
    x.lineWidth = 2;
    for (let i = 0; i < 14; i++) {
      const t = i / 13,
        y = H * 0.62 + Math.pow(t, 2.2) * H * 0.38;
      x.beginPath();
      x.moveTo(0, y);
      x.lineTo(W, y);
      x.stroke();
    }
    for (let i = -12; i <= 12; i++) {
      x.beginPath();
      x.moveTo(W / 2 + i * 18, H * 0.62);
      x.lineTo(W / 2 + i * 150, H);
      x.stroke();
    }
    out.push(['sample-sunset', c]);
  }
  {
    const W = 1000,
      H = 1000,
      [c, x] = mk(W, H),
      r = mulberry32(9);
    const cols = ['#ffffff', '#f5e94a', '#3ee0ff', '#41e06b', '#ff45d6', '#ff3b3b', '#2f43ff', '#111111'];
    cols.forEach((col, i) => {
      x.fillStyle = col;
      x.fillRect((i * W) / 8, 0, W / 8 + 1, H * 0.7);
    });
    for (let i = 0; i < 16; i++) {
      x.fillStyle = `hsl(${i * 22},80%,${20 + i * 4}%)`;
      x.fillRect((i * W) / 16, H * 0.7, W / 16 + 1, H * 0.12);
    }
    const g = x.createLinearGradient(0, 0, W, 0);
    g.addColorStop(0, '#000');
    g.addColorStop(1, '#fff');
    x.fillStyle = g;
    x.fillRect(0, H * 0.82, W, H * 0.18);
    x.strokeStyle = '#000';
    x.lineWidth = 60;
    x.beginPath();
    x.arc(W / 2, H * 0.42, H * 0.24, 0, Math.PI * 2);
    x.stroke();
    for (let i = 0; i < 600; i++) {
      x.fillStyle = `rgba(255,255,255,${r() * 0.25})`;
      x.fillRect(r() * W, r() * H, r() * 30, 1);
    }
    out.push(['sample-bars', c]);
  }
  return Promise.all(out.map(async ([name, c]) => registerMedia(await canvasPng(c), name, 'sample')));
}
