// A still of this frame from the native desktop app (File > Export this frame as PNG, through app.still): a 4K
// PNG with alpha is written on a thread; then F1 opens the keyboard shortcuts. Needs `cargo build --release -p app`
// in native/ (NATIVE_APP picks another exe). Writes the window to native/target/help-window.png.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm, stat } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-still-'));
const controlFile = join(dir, 'control.json');
const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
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

  await rpc('app.generator', { type: 'text' });
  await sleep(300);
  const out = join(dir, 'still.png');
  await assert.rejects(rpc('app.still', {}), /takes out/);
  await rpc('app.still', { out, size: 4096 });
  for (let i = 0; i < 100 && !existsSync(out); i++) {
    await rpc('app.input', {});
    await sleep(100);
  }
  await sleep(300);
  const png = await readFile(out);
  // PNG header: width and height (big-endian) at 16 and 20, colour type 6 (RGBA) at 25.
  const [w, h, type] = [png.readUInt32BE(16), png.readUInt32BE(20), png[25]];
  assert.equal(Math.max(w, h), 4096, `4K on the long side: ${w}x${h}`);
  assert.equal(type, 6, 'RGBA (alpha kept)');
  assert.ok((await stat(out)).size > 1000);

  await rpc('app.input', { events: [{ key: 'F1' }] });
  await sleep(300);
  const shot = await rpc('app.screenshot', { out: join(repo, 'native/target/help-window.png') });
  console.log(`still e2e: ${w}x${h} RGBA PNG; F1 shortcuts in ${shot.path}`);
  ws.close();
} finally {
  app.kill();
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
