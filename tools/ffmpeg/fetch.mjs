// Fetch the pinned LGPL ffmpeg for this platform into apps/desktop/resources/ffmpeg/<platform>-<arch>/.
// Windows: BtbN's win64-lgpl build (checksum-pinned). macOS: built from source by tools/ffmpeg/build-macos.sh.
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readdir, rm, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '../..');
const target = `${process.platform}-${process.arch}`;
const out = join(root, 'apps/desktop/resources/ffmpeg', target);

const PINNED = {
  'win32-x64': {
    url: 'https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-10-20-13-08/ffmpeg-n8.1.3-18-g46d899d7a0-win64-lgpl-8.1.zip',
    sha256: '26634a5e06429c4f51ed08ba518923f928c5e4a49ed0ee62f701e035227b91a7',
    source: 'https://github.com/FFmpeg/FFmpeg/tree/46d899d7a0',
  },
};

const exe = process.platform === 'win32' ? '.exe' : '';
if (existsSync(join(out, 'ffmpeg' + exe)) && !process.argv.includes('--force')) {
  console.log(`ffmpeg already present in ${out}`);
  process.exit(0);
}

if (process.platform === 'darwin') {
  console.log('Building LGPL ffmpeg from source (a few minutes)…');
  execFileSync('bash', [join(root, 'tools/ffmpeg/build-macos.sh'), out], { stdio: 'inherit' });
  process.exit(0);
}

const pin = PINNED[target];
if (!pin) throw new Error(`No pinned ffmpeg for ${target}. Add one to tools/ffmpeg/fetch.mjs.`);

const tmp = await mkdtemp(join(tmpdir(), 'moshpit-ffmpeg-'));
try {
  console.log(`Downloading ${pin.url}`);
  const res = await fetch(pin.url);
  if (!res.ok) throw new Error(`Download failed (${res.status}). BtbN prunes old autobuilds: pick a new win64-lgpl zip, then update the url and sha256 here.`);
  const zip = Buffer.from(await res.arrayBuffer());
  const sum = createHash('sha256').update(zip).digest('hex');
  if (sum !== pin.sha256) throw new Error(`Checksum mismatch: got ${sum}`);
  await writeFile(join(tmp, 'ff.zip'), zip);
  // Windows' bsdtar reads zips; a GNU tar earlier on PATH (Git Bash) does not.
  execFileSync(join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'tar.exe'), ['-xf', 'ff.zip'], { cwd: tmp });
  const [dir] = (await readdir(tmp)).filter((d) => d.startsWith('ffmpeg-'));
  await mkdir(out, { recursive: true });
  for (const f of ['ffmpeg.exe', 'ffprobe.exe']) await copyFile(join(tmp, dir, 'bin', f), join(out, f));
  await copyFile(join(tmp, dir, 'LICENSE.txt'), join(out, 'LICENSE.txt'));
  const conf = execFileSync(join(out, 'ffmpeg.exe'), ['-hide_banner', '-buildconf']).toString();
  await writeFile(join(out, 'BUILD.txt'), `Downloaded from ${pin.url}\nsha256 ${pin.sha256}\nSource: ${pin.source}\n\n${conf}`);
  console.log(`ffmpeg ready in ${out}`);
} finally {
  await rm(tmp, { recursive: true, force: true });
}
