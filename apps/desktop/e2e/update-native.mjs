// Updates in the native desktop app, against a feed served here: a newer version is found and offered, its
// download is checked against the signature (a throwaway key made for this run), a tampered download and a
// package signed with another key are refused, a feed with nothing newer says so, and a scripted session
// never checks by itself. The installer itself is not run (it would replace the installed app): the test
// stops at "downloaded and checked".
// Needs `cargo build --release -p app` in native/ and cargo-packager (`cargo install cargo-packager --locked`).
// Writes native/target/update-window.png.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { homedir, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const win = process.platform === 'win32';
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', win ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const packager = join(homedir(), '.cargo/bin', win ? 'cargo-packager.exe' : 'cargo-packager');
if (!existsSync(packager)) throw new Error('cargo-packager is missing: cargo install cargo-packager --locked');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-update-'));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Two throwaway keys, and a stand-in package signed with each.
const sign = (key, file) => execFileSync(packager, ['signer', 'sign', '-k', key, '--password', '', file], { stdio: 'ignore' });
for (const k of ['ours', 'theirs']) execFileSync(packager, ['signer', 'generate', '--ci', '--password', '', '--path', join(dir, `${k}.key`), '-f'], { stdio: 'ignore' });
const pubkey = (await readFile(join(dir, 'ours.key.pub'), 'utf8')).trim();
const pack = join(dir, 'app_9.9.9_x64-setup.exe');
await writeFile(pack, Buffer.alloc(300_000, 7));
sign(join(dir, 'ours.key'), pack);
const signature = (await readFile(`${pack}.sig`, 'utf8')).trim();
sign(join(dir, 'theirs.key'), pack);
const foreign = (await readFile(`${pack}.sig`, 'utf8')).trim();

// The feed: what it answers is set per step.
let feed = null;
let body = await readFile(pack);
const asked = [];
const server = createServer((req, res) => {
  // GitHub answers a release's files with a redirect to where they are kept.
  if (req.url.startsWith('/releases/')) return res.writeHead(302, { location: req.url.replace(/^\/releases\/(latest\/download|download\/[^/]+)/, '') }).end();
  asked.push(`${req.url} ${req.headers['user-agent'] ?? ''}`);
  if (req.url.startsWith('/latest-')) {
    if (!feed) return res.writeHead(204).end();
    res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(feed));
  } else if (req.url === '/pack.exe') {
    res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-length': body.length }).end(body);
  } else res.writeHead(404).end();
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}`;
const release = (version, sig) => ({ version, pub_date: '2026-12-14T00:00:00Z', url: `${base}/releases/download/native-v9.9.9/pack.exe`, signature: sig, format: win ? 'nsis' : process.platform === 'darwin' ? 'app' : 'appimage', notes: 'Slit-scan plays at full rate.' });

/** Run the app, give `run` an rpc function, then close it. */
async function session(run, env = {}) {
  const controlFile = join(dir, `control-${Date.now()}.json`);
  const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_SETTINGS_FILE: join(dir, 'settings.json'), MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)), MOSHPIT_UPDATE_URL: `${base}/releases/latest/download/latest-{{target}}-{{arch}}.json`, MOSHPIT_UPDATE_PUBKEY: pubkey, ...env }, stdio: 'ignore' });
  try {
    let info;
    for (let i = 0; i < 150 && !info; i++) info = await readFile(controlFile, 'utf8').then(JSON.parse).catch(() => sleep(100));
    assert.ok(info?.port && info.token, 'the app wrote its connection file');
    const ws = new WS(`ws://127.0.0.1:${info.port}/?token=${info.token}`);
    await new Promise((res, rej) => { ws.on('open', res); ws.on('error', rej); });
    let id = 1;
    const rpc = (method, params = {}) => new Promise((res, rej) => {
      const my = id++;
      const on = (data) => {
        const m = JSON.parse(String(data));
        if (m.id !== my) return;
        ws.off('message', on);
        if (m.error) rej(new Error(m.error.message));
        else res(m.result);
      };
      ws.on('message', on);
      ws.send(JSON.stringify({ jsonrpc: '2.0', id: my, method, params }));
    });
    await run(rpc);
    ws.close();
  } finally {
    app.kill();
    await sleep(300);
  }
}
/** app.update's state once it is no longer `busy`. */
async function settled(rpc, params = {}) {
  let s = await rpc('app.update', params);
  for (let i = 0; i < 200 && ['checking', 'downloading'].includes(s.state); i++) {
    await sleep(100);
    await rpc('app.input', { events: [{ move: [3, 3] }] });
    s = await rpc('app.update');
  }
  return s;
}

try {
  await session(async (rpc) => {
    // A scripted session doesn't check by itself.
    await sleep(1500);
    let s = await rpc('app.update');
    assert.equal(s.on, true, 'the feed is set');
    assert.equal(s.state, 'idle');
    assert.equal(asked.length, 0, `nothing was asked of the feed: ${asked}`);

    // Nothing newer.
    s = await settled(rpc, { check: true });
    assert.equal(s.state, 'current', JSON.stringify(s));
    assert.match(asked[0], /^\/latest-(windows|macos|linux)-(x86_64|aarch64)\.json /, 'the feed was asked for this system');
    assert.ok(!asked[0].includes(homedir()), 'the request carries nothing of the user');

    // The same version: still nothing.
    feed = release(s.current, signature);
    s = await settled(rpc, { check: true });
    assert.equal(s.state, 'current', 'the same version is not an update');

    // A newer one: offered, with its notes.
    feed = release('9.9.9', signature);
    s = await settled(rpc, { check: true });
    assert.equal(s.state, 'available', JSON.stringify(s));
    assert.equal(s.version, '9.9.9');
    assert.match(s.detail, /Slit-scan/);
    assert.equal(s.open, true, 'the window shows it');
    await rpc('app.screenshot', { out: join(repo, 'native/target/update-window.png') });

    // Its download matches the signature.
    s = await settled(rpc, { download: true });
    assert.equal(s.state, 'ready', JSON.stringify(s));
    assert.equal(s.installed, false, 'a build that was not installed does not replace itself');
    await assert.rejects(rpc('app.update', { install: true }), /wasn't installed/);
  });

  // A download changed on the way is refused.
  await session(async (rpc) => {
    body = Buffer.from(body);
    body[1000] ^= 1;
    let s = await settled(rpc, { check: true });
    assert.equal(s.state, 'available');
    s = await settled(rpc, { download: true });
    assert.equal(s.state, 'failed', JSON.stringify(s));
    assert.match(s.detail, /wasn't installed/);
    body[1000] ^= 1;
  });

  // A package signed with someone else's key is refused.
  await session(async (rpc) => {
    feed = release('9.9.9', foreign);
    let s = await settled(rpc, { check: true });
    s = await settled(rpc, { download: true });
    assert.equal(s.state, 'failed', JSON.stringify(s));
  });

  // A build without a feed says so.
  await session(async (rpc) => {
    const s = await settled(rpc, { check: true });
    assert.equal(s.on, false);
    assert.equal(s.state, 'failed');
    assert.match(s.detail, /no update feed/);
  }, { MOSHPIT_UPDATE_URL: '' });

  console.log('update e2e: nothing newer, a newer version offered, its signature checked, tampered and foreign packages refused; window', join(repo, 'native/target/update-window.png'));
} finally {
  server.close();
  await rm(dir, { recursive: true, force: true });
}
