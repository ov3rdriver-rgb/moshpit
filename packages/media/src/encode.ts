import { rm } from 'node:fs/promises';
import { ffmpegBin, run, runToEnd } from './ffmpeg';
import { FORMATS, type AudioInput, type EncodeOptions, type ExportFormat } from './types';

/** The OS's own H.264 encoder: the OS vendor carries the patent licence, and the LGPL build has no x264. */
export const h264Encoder = () => (process.platform === 'darwin' ? 'h264_videotoolbox' : 'h264_mf');

/** 4:2:0 codecs need even dimensions: pad odd sizes by one transparent pixel. */
const EVEN = 'pad=ceil(iw/2)*2:ceil(ih/2)*2:color=black@0';

function videoArgs(o: EncodeOptions): string[] {
  switch (o.format) {
    case 'png-seq': return ['-c:v', 'png', '-pix_fmt', 'rgba', '-f', 'image2'];
    case 'prores4444': return ['-c:v', 'prores_ks', '-profile:v', '4444', '-pix_fmt', 'yuva444p10le', '-vendor', 'apl0'];
    case 'h264': {
      const mbps = Math.max(4, Math.round((o.width * o.height * o.fps) / 1e6 * 0.25));
      return ['-vf', EVEN, '-c:v', h264Encoder(), '-b:v', `${mbps}M`, '-pix_fmt', process.platform === 'darwin' ? 'yuv420p' : 'nv12', '-movflags', '+faststart'];
    }
    case 'vp9': return ['-vf', EVEN, '-c:v', 'libvpx-vp9', '-pix_fmt', 'yuva420p', '-b:v', '0', '-crf', '30', '-row-mt', '1', '-deadline', 'good', '-cpu-used', '4', '-auto-alt-ref', '0'];
    case 'gif': return ['-filter_complex', '[0:v]split[a][b];[a]palettegen=reserve_transparent=1:stats_mode=diff[p];[b][p]paletteuse=alpha_threshold=128:dither=bayer', '-loop', '0'];
  }
}

const audioCodec: Partial<Record<ExportFormat, string[]>> = {
  prores4444: ['-c:a', 'pcm_s16le'],
  h264: ['-c:a', 'aac', '-b:a', '256k'],
  vp9: ['-c:a', 'libopus', '-b:a', '192k'],
};

/**
 * A piece's volume filter: its gain, shaped by its clip's fades as linear ramps in clip time (`t` is piece time,
 * so the clip time is t + offset). Commas inside the expression are escaped for the filter graph.
 */
export function volume(p: AudioInput): string {
  const f = p.fades, terms: string[] = [];
  if (f?.fadeIn) terms.push(`clip((t+${f.offset.toFixed(6)})/${f.fadeIn.toFixed(6)}\\,0\\,1)`);
  if (f?.fadeOut) terms.push(`clip((${(f.length - f.offset).toFixed(6)}-t)/${f.fadeOut.toFixed(6)}\\,0\\,1)`);
  return terms.length ? `volume='${[p.gain.toFixed(4), ...terms].join('*')}':eval=frame` : `volume=${p.gain.toFixed(4)}`;
}

/**
 * Mix the audio pieces (inputs 1…n) into one track the length of the video: each is delayed to its place and
 * gain-adjusted, then summed without normalising (stems keep their levels), padded with silence and cut to length.
 */
function audioMix(pieces: AudioInput[], seconds: number, codec: string[]): string[] {
  const chains = pieces.map((p, i) => {
    const ms = Math.max(0, Math.round(p.at * 1000));
    // Reverse and retime first (tape-style: the sample rate is re-labelled, so the pitch moves with the speed,
    // as the Web Audio playback does), then the fades run in output time.
    const time = [
      ...(p.reverse ? ['areverse'] : []),
      ...(p.speed && p.speed !== 1 ? [`asetrate=${Math.round(48000 * p.speed)}`, 'aresample=48000'] : []),
    ];
    return `[${i + 1}:a]aresample=48000,aformat=channel_layouts=stereo,${[...time, volume(p)].join(',')},adelay=${ms}:all=1[a${i}]`;
  });
  const mix = `${pieces.map((_, i) => `[a${i}]`).join('')}amix=inputs=${pieces.length}:normalize=0:duration=longest,apad,atrim=end=${seconds.toFixed(6)}[aout]`;
  return ['-filter_complex', [...chains, mix].join(';'), '-map', '0:v', '-map', '[aout]', ...codec];
}

/**
 * An encoder fed raw RGBA frames. `write` resolves when ffmpeg has taken the frame (backpressure);
 * `end` resolves when the file is complete; `cancel` stops and deletes the partial output.
 */
export class Encoder {
  private proc;
  private closed: Promise<void>;
  private stderr = '';
  private written = 0;

  constructor(private o: EncodeOptions) {
    const pieces = FORMATS[o.format].audio ? (o.audio ?? []).filter((p) => p.duration > 0) : [];
    const args = [
      '-v', 'error', '-nostdin', '-y',
      '-f', 'rawvideo', '-pix_fmt', 'rgba', '-s', `${o.width}x${o.height}`, '-r', String(o.fps), '-i', 'pipe:0',
      ...pieces.flatMap((p) => ['-ss', p.start.toFixed(6), '-t', p.duration.toFixed(6), '-i', p.path]),
      ...(pieces.length ? audioMix(pieces, o.frames / o.fps, audioCodec[o.format]!) : []),
      ...videoArgs(o),
      '-frames:v', String(o.frames), o.out,
    ];
    this.proc = run(ffmpegBin(), args);
    this.proc.stderr.on('data', (b: Buffer) => { this.stderr = (this.stderr + b).slice(-4000); });
    this.proc.stdin.on('error', () => { /* surfaced through `closed` */ });
    this.closed = new Promise((res, rej) => {
      this.proc.on('error', rej);
      this.proc.on('close', (code, signal) => (code === 0 ? res() : rej(new Error(signal ? 'Export cancelled.' : `Encode failed: ${this.stderr.trim().split('\n').slice(-3).join(' | ')}`))));
    });
    this.closed.catch(() => {});
  }

  get framesWritten() { return this.written; }

  write(rgba: Uint8Array): Promise<void> {
    if (rgba.length !== this.o.width * this.o.height * 4) throw new Error('Frame size does not match the encoder.');
    this.written++;
    return new Promise((res, rej) => {
      if (this.proc.stdin.write(rgba)) res();
      else this.proc.stdin.once('drain', res);
      this.closed.catch(rej);
    });
  }

  async end() {
    this.proc.stdin.end();
    await this.closed;
  }

  async cancel() {
    this.proc.kill();
    await this.closed.catch(() => {});
    if (this.o.format !== 'png-seq') await rm(this.o.out, { force: true });
  }
}

/** Transcode to an all-intra MJPEG proxy at `scale` of the source size, for instant scrubbing. */
export function makeProxy(path: string, out: string, scale = 0.5, onProgress?: (seconds: number) => void) {
  return runToEnd(ffmpegBin(), [
    '-v', 'error', '-nostdin', '-y', '-progress', 'pipe:2', '-i', path, '-an',
    '-vf', `scale=trunc(iw*${scale}/2)*2:trunc(ih*${scale}/2)*2`, '-c:v', 'mjpeg', '-q:v', '3', '-pix_fmt', 'yuvj420p', out,
  ], (line) => {
    const m = /^out_time_us=(\d+)/.exec(line);
    if (m && onProgress) onProgress(Number(m[1]) / 1e6);
  });
}
