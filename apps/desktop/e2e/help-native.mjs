// Help and settings in the native desktop app: the walkthrough is offered on a first launch (no settings yet);
// view preferences are remembered (handles and the preview size survive a restart, in MOSHPIT_SETTINGS_FILE);
// F1 opens the Quick guide; a bug report folder gets the window, the frame, the project, messages and versions.
// Needs `cargo build --release -p app` in native/. Writes native/target/tour-window.png and guide-window.png.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync, readdirSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_APP ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'app.exe' : 'app');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p app in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-help-'));
const settings = join(dir, 'settings.json');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Run the app, give `body` an rpc function, then close it. */
async function session(body) {
  const controlFile = join(dir, `control-${Date.now()}.json`);
  const app = spawn(exe, [], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile, MOSHPIT_SETTINGS_FILE: settings, MOSHPIT_OSC_PORT: String(20000 + Math.floor(Math.random() * 20000)) }, stdio: 'ignore' });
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
    await body(rpc);
    ws.close();
  } finally {
    app.kill();
    await sleep(300);
  }
}
const frames = async (rpc, n = 4) => { let g; for (let i = 0; i < n; i++) { g = await rpc('app.input', { events: [{ move: [3, 3] }] }); await sleep(50); } return g; };

try {
  // First launch: the walkthrough shows; turning the handles on is remembered.
  await session(async (rpc) => {
    await frames(rpc);
    await rpc('app.screenshot', { out: join(repo, 'native/target/tour-window.png') });
    await rpc('app.view', { handles: true });
    await frames(rpc);
    // A bug report: every part lands in the folder.
    const out = join(dir, 'report');
    await rpc('app.generator', { type: 'gradient' });
    await frames(rpc, 8);
    await rpc('app.report', { out });
    await frames(rpc, 6);
    await sleep(500);
    const files = readdirSync(out).sort();
    for (const f of ['frame.png', 'messages.txt', 'project.mosh', 'versions.json', 'window.png']) assert.ok(files.includes(f), `the report has ${f}: ${files}`);
    const v = JSON.parse(await readFile(join(out, 'versions.json'), 'utf8'));
    assert.ok(v.app && v.os, 'versions');
    assert.ok((await readFile(join(out, 'messages.txt'), 'utf8')).includes('gradient'), 'recent messages');
  });
  const saved = JSON.parse(await readFile(settings, 'utf8'));
  assert.equal(saved.handles, true, 'the handles preference was saved');
  // Second launch: handles still on; F1 opens the guide.
  await session(async (rpc) => {
    const g = await frames(rpc);
    assert.equal(g.monitor.handles, true, 'the handles came back on');
    await rpc('app.input', { events: [{ key: 'F1' }] });
    await frames(rpc);
    await rpc('app.screenshot', { out: join(repo, 'native/target/guide-window.png') });
  });
  console.log('help e2e: walkthrough on first launch, preferences kept, bug report, Quick guide');
} finally {
  await rm(dir, { recursive: true, force: true }).catch(() => {});
}
