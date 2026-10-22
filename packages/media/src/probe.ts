import { createHash } from 'node:crypto';
import { open, stat } from 'node:fs/promises';
import { ffprobeBin, runToEnd } from './ffmpeg';
import type { VideoInfo } from './types';

const rate = (s: string | undefined) => {
  const [a, b] = (s ?? '0/1').split('/').map(Number);
  return b ? a / b : a;
};

export async function probe(path: string): Promise<VideoInfo> {
  const json = JSON.parse((await runToEnd(ffprobeBin(), ['-v', 'error', '-print_format', 'json', '-show_streams', '-show_format', path])).toString());
  const streams: Record<string, unknown>[] = json.streams ?? [];
  const v = streams.find((s) => s.codec_type === 'video' && !(s.disposition as { attached_pic?: number })?.attached_pic);
  if (!v) throw new Error('That file has no video stream.');
  const fps = rate(v.avg_frame_rate as string) || rate(v.r_frame_rate as string) || 30;
  const duration = Number(v.duration ?? json.format?.duration ?? 0);
  const side = (v.side_data_list as { rotation?: number }[] | undefined)?.find((d) => d.rotation !== undefined);
  const rotation = ((Number(side?.rotation ?? (v.tags as { rotate?: string })?.rotate ?? 0) % 360) + 360) % 360;
  const swap = rotation === 90 || rotation === 270;
  return {
    width: Number(swap ? v.height : v.width), height: Number(swap ? v.width : v.height),
    fps, duration,
    frames: Number(v.nb_frames) || Math.max(1, Math.round(duration * fps)),
    codec: String(v.codec_name), hasAudio: streams.some((s) => s.codec_type === 'audio'), rotation,
  };
}

/**
 * A content hash that doesn't read whole multi-gigabyte videos: size plus the first and last 4 MB.
 * Good enough to notice a relinked or replaced file.
 */
export async function quickHash(path: string): Promise<string> {
  const { size } = await stat(path), h = createHash('sha256'), CHUNK = 4 << 20;
  h.update(String(size));
  const f = await open(path, 'r');
  try {
    for (const pos of size > 2 * CHUNK ? [0, size - CHUNK] : [0]) {
      const b = Buffer.alloc(Math.min(CHUNK * 2, size - pos));
      await f.read(b, 0, b.length, pos);
      h.update(b);
    }
  } finally {
    await f.close();
  }
  return 'q' + h.digest('hex');
}
