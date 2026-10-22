// Locating and running the bundled LGPL ffmpeg. Nothing here links ffmpeg: it always runs as a separate process.
import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const exe = process.platform === 'win32' ? '.exe' : '';
const repoDir = () => join(dirname(fileURLToPath(import.meta.url)), '../../../apps/desktop/resources/ffmpeg', `${process.platform}-${process.arch}`);

let dir: string | null = null;

/** Point the wrappers at a folder holding ffmpeg and ffprobe (the packaged app's resources). */
export function setFfmpegDir(d: string) {
  dir = d;
}

export function ffmpegDir(): string {
  const d = dir ?? process.env.MOSHPIT_FFMPEG_DIR ?? repoDir();
  if (!existsSync(join(d, 'ffmpeg' + exe))) throw new Error(`ffmpeg not found in ${d}. Run \`node tools/ffmpeg/fetch.mjs\`.`);
  return d;
}

export const ffmpegBin = () => join(ffmpegDir(), 'ffmpeg' + exe);
export const ffprobeBin = () => join(ffmpegDir(), 'ffprobe' + exe);

export const run = (bin: string, args: string[]): ChildProcessWithoutNullStreams =>
  spawn(bin, args, { windowsHide: true });

/** Run to completion, collecting stdout. Rejects with the tail of stderr on failure. */
export function runToEnd(bin: string, args: string[], onStderr?: (line: string) => void): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const p = run(bin, args), out: Buffer[] = [];
    let err = '';
    p.stdout.on('data', (b: Buffer) => out.push(b));
    p.stderr.on('data', (b: Buffer) => {
      const s = b.toString();
      err = (err + s).slice(-4000);
      if (onStderr) for (const l of s.split(/\r?\n/)) if (l) onStderr(l);
    });
    p.on('error', reject);
    p.on('close', (code) => (code === 0 ? resolve(Buffer.concat(out)) : reject(new Error(`${bin.split(/[\\/]/).pop()} failed (${code}): ${err.trim().split('\n').slice(-3).join(' | ')}`))));
  });
}
