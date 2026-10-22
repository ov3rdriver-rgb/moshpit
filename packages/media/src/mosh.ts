// Codec datamosh: a real broken-codec mosh through the bundled LGPL ffmpeg. The clip (or two clips spliced) is
// encoded to MPEG-4 Part 2 with no B-frames, every keyframe but the first is dropped at the packet level, and the
// broken stream is decoded back to frames: later frames' motion then smears over whatever picture came before.
// Everything comes from the params, so the result can be remade.
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { ffmpegBin, runToEnd } from './ffmpeg';
import type { CodecMoshParams } from './types';

/** Render a codec mosh to `out` (ProRes 422, so it decodes fast and exactly). */
export async function codecMosh(o: CodecMoshParams, out: string): Promise<void> {
  if (!o.pieces.length || o.pieces.length > 2) throw new Error('Codec mosh takes one or two pieces.');
  const dir = await mkdtemp(join(tmpdir(), 'moshpit-mosh-'));
  try {
    const joined = join(dir, 'joined.avi'), broken = join(dir, 'broken.avi');
    const norm = `scale=${o.width}:${o.height}:force_original_aspect_ratio=increase,crop=${o.width}:${o.height},setsar=1,fps=${o.fps}`;
    const inputs = o.pieces.flatMap((p) => ['-ss', p.in.toFixed(6), '-t', p.duration.toFixed(6), '-i', p.path]);
    const graph = o.pieces.length === 2 ? `[0:v]${norm}[a];[1:v]${norm}[b];[a][b]concat=n=2:v=1[v]` : `[0:v]${norm}[v]`;
    const cuts = o.pieces.length === 2 ? [o.pieces[0].duration] : (o.cuts ?? []);
    await runToEnd(ffmpegBin(), [
      '-v', 'error', '-nostdin', '-y', ...inputs, '-filter_complex', graph, '-map', '[v]', '-an',
      '-c:v', 'mpeg4', '-q:v', String(Math.round(Math.max(2, Math.min(31, o.quality)))), '-bf', '0', '-g', '100000',
      '-force_key_frames', ['0', ...cuts.map((c) => c.toFixed(4))].join(','), '-f', 'avi', joined,
    ]);
    // Drop every keyframe after the first, without re-encoding.
    await runToEnd(ffmpegBin(), ['-v', 'error', '-nostdin', '-y', '-i', joined, '-c', 'copy', '-bsf:v', 'noise=drop=key*gt(n\\,0)', '-f', 'avi', broken]);
    await runToEnd(ffmpegBin(), ['-v', 'error', '-nostdin', '-y', '-i', broken, '-c:v', 'prores_ks', '-profile:v', '2', '-pix_fmt', 'yuv422p10le', out]);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}
