// Writes the update feed for the packages in a folder: for every signed package (cargo packager writes
// `<package>.sig` beside it when CARGO_PACKAGER_SIGN_PRIVATE_KEY is set) one `latest-<system>-<processor>.json`
// in cargo-packager-updater's one-platform form. The app asks for
// `<base>/latest-{{target}}-{{arch}}.json` (its MOSHPIT_UPDATE_URL) and downloads `<base>/<package>`.
//   node native/scripts/feed.mjs <package dir> <version> <base address> [notes file]
// Upload the package and the json to the base address, the json last.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [dir, version, base, notesFile] = process.argv.slice(2);
if (!dir || !version || !base) {
  console.error('usage: node feed.mjs <package dir> <version> <base address> [notes file]');
  process.exit(2);
}
const system = { win32: 'windows', darwin: 'macos', linux: 'linux' }[process.platform];
const arch = { x64: 'x86_64', arm64: 'aarch64', ia32: 'i686', arm: 'armv7' }[process.arch];
// The package the updater installs on each system, by its ending.
const formats = [['-setup.exe', 'nsis'], ['.msi', 'wix'], ['.app.tar.gz', 'app'], ['.AppImage', 'appimage']];
const signed = readdirSync(dir).filter((f) => f.endsWith('.sig') && f.includes(version));
let wrote = 0;
for (const sig of signed) {
  const name = sig.slice(0, -4);
  const format = formats.find(([end]) => name.endsWith(end))?.[1];
  if (!format) continue;
  const feed = {
    version,
    pub_date: new Date().toISOString().replace(/\.\d+Z$/, 'Z'),
    url: `${base.replace(/\/+$/, '')}/${encodeURIComponent(name)}`,
    signature: readFileSync(join(dir, sig), 'utf8').trim(),
    format,
    notes: notesFile ? readFileSync(notesFile, 'utf8').trim() : '',
  };
  const out = join(dir, `latest-${system}-${arch}.json`);
  writeFileSync(out, JSON.stringify(feed, null, 1) + '\n');
  console.log(`feed: ${out} (${name})`);
  wrote++;
}
if (!wrote) {
  console.error(`No signed package for ${version} in ${dir}: set CARGO_PACKAGER_SIGN_PRIVATE_KEY when packaging.`);
  process.exit(1);
}
