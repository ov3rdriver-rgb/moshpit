// The `moshpit` command line: `<app> --cli <command> …` runs a job in a hidden window (the app's own engine,
// workers and encoders) and exits with its result. See packages/cli for the `moshpit` launcher.
import { app, BrowserWindow, ipcMain } from 'electron';
import { watch, type FSWatcher } from 'node:fs';
import { mkdir, readdir, writeFile } from 'node:fs/promises';
import { dirname, extname, join, resolve } from 'node:path';
import type { CliJob } from '../shared/api';

export const CLI = process.argv.includes('--cli');

export const USAGE = `moshpit — render Moshpit projects from the command line

  moshpit render <project.mosh> -o <out> [--comp <name>] [--range <in>-<out>] [--size <px>] [--frame <n>] [--watch]
      out: .png (one frame), .mp4 (H.264), .mov (ProRes 4444), .webm (VP9), .gif, or name_%05d.png (sequence)
  moshpit variations <project.mosh> -n <count> -o <dir> [--comp <name>] [--size <px>] [--frame <n>]
  moshpit batch --recipe "<name>" --in <dir> -o <dir> [--variations <n>] [--size <px>]

  --range is in frames (end exclusive); --size is the long side in pixels (default: the comp's).`;

/** Parse `--cli` arguments into a job, or throw a usage error. */
export function parseCli(argv: string[]): CliJob {
  const args = argv.slice(argv.indexOf('--cli') + 1);
  const [command, ...rest] = args;
  const flags: Record<string, string> = {}, positional: string[] = [];
  for (let i = 0; i < rest.length; i++) {
    const a = rest[i];
    if (a === '--watch') flags.watch = '1';
    else if (a.startsWith('-')) flags[a.replace(/^-+/, '')] = rest[++i] ?? '';
    else positional.push(a);
  }
  const num = (k: string) => (flags[k] !== undefined ? Number(flags[k]) : undefined);
  const out = flags.o ?? flags.out;
  if (command === 'render') {
    if (!positional[0] || !out) throw new Error('render needs a project and -o <out>.');
    const range = flags.range?.match(/^(\d+)-(\d+)$/);
    if (flags.range && !range) throw new Error('--range is <in>-<out> in frames, e.g. 0-120.');
    return {
      command, project: resolve(positional[0]), out: resolve(out), comp: flags.comp, size: num('size'), frame: num('frame'),
      range: range ? { in: Number(range[1]), out: Number(range[2]) } : undefined, watch: !!flags.watch,
    };
  }
  if (command === 'variations') {
    if (!positional[0] || !out) throw new Error('variations needs a project and -o <dir>.');
    return { command, project: resolve(positional[0]), out: resolve(out), comp: flags.comp, size: num('size'), frame: num('frame'), count: num('n') ?? 6 };
  }
  if (command === 'batch') {
    if (!flags.recipe || !flags.in || !out) throw new Error('batch needs --recipe, --in <dir> and -o <dir>.');
    return { command, recipe: flags.recipe, input: resolve(flags.in), out: resolve(out), count: num('variations') ?? 1, size: num('size') };
  }
  throw new Error(command ? `Unknown command "${command}".` : 'No command given.');
}

const IMAGE_EXT = ['.png', '.jpg', '.jpeg', '.webp', '.bmp'];

/** Run the job: a hidden window does the work; main prints, writes files and watches. */
export function runCli(createWindow: () => BrowserWindow) {
  let job: CliJob;
  try {
    job = parseCli(process.argv);
  } catch (e) {
    process.stderr.write(`${e instanceof Error ? e.message : e}\n\n${USAGE}\n`);
    app.exit(2);
    return;
  }
  // The launcher (packages/cli) gives its pid: when it goes, so do we (watch mode would run on otherwise).
  const parent = Number(process.env.MOSHPIT_CLI_PARENT);
  if (parent > 0)
    setInterval(() => {
      try {
        process.kill(parent, 0);
      } catch {
        app.exit(130);
      }
    }, 1000).unref();
  ipcMain.handle('cli:job', () => job);
  ipcMain.on('cli:log', (_e, line: string) => process.stdout.write(line + '\n'));
  ipcMain.on('cli:done', (_e, code: number, message?: string) => {
    if (message) process.stderr.write(message + '\n');
    app.exit(code);
  });
  ipcMain.handle('cli:write', async (_e, path: string, bytes: Uint8Array) => {
    await mkdir(dirname(path), { recursive: true });
    await writeFile(path, bytes);
  });
  ipcMain.handle('cli:images', async (_e, dir: string) =>
    (await readdir(dir)).filter((f) => IMAGE_EXT.includes(extname(f).toLowerCase())).sort().map((f) => join(dir, f)),
  );
  // Watch mode: resolve once any of the paths changes (debounced, so a save's several writes count once).
  ipcMain.handle('cli:wait-change', (_e, paths: string[]) =>
    new Promise<string>((done) => {
      const watchers: FSWatcher[] = [];
      let timer: NodeJS.Timeout | undefined;
      for (const p of paths) {
        try {
          watchers.push(
            watch(p, () => {
              clearTimeout(timer);
              timer = setTimeout(() => {
                for (const w of watchers) w.close();
                done(p);
              }, 300);
            }),
          );
        } catch {
          /* a missing file can't be watched */
        }
      }
    }),
  );
  createWindow();
}
