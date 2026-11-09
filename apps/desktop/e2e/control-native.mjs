// The control API and MCP server against the native engine (native/crates/control via `cli serve`), with the same
// checks as control.mjs runs against the Electron app: the token and origin checks, the JSON-RPC methods, then the
// MCP servers (packages/cli's, and the native `cli mcp`) through a real MCP client. Needs `cargo build --release -p cli` in native/.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const exe = process.env.NATIVE_CLI ?? join(repo, 'native/target/release', process.platform === 'win32' ? 'cli.exe' : 'cli');
if (!existsSync(exe)) throw new Error(`${exe} is missing: run cargo build --release -p cli in native/`);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-native-control-'));
const controlFile = join(dir, 'control.json');
const t0 = Date.now();
const images = ['src0.png', 'src1.png', 'src2.png'].map((f) => join(repo, 'packages/engine/test/goldens/sources', f));
const server = spawn(exe, ['serve', '--new', ...images], { env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile }, stdio: ['ignore', 'pipe', 'inherit'] });
const sdk = createRequire(join(repo, 'packages/cli/package.json'));
const { Client } = await import(pathToFileURL(sdk.resolve('@modelcontextprotocol/sdk/client/index.js')).href);
const { StdioClientTransport } = await import(pathToFileURL(sdk.resolve('@modelcontextprotocol/sdk/client/stdio.js')).href);
let mcp;
try {
  let info;
  for (let i = 0; i < 100 && !info; i++) info = await readFile(controlFile, 'utf8').then(JSON.parse).catch(() => new Promise((r) => setTimeout(r, 100)));
  assert.ok(info?.port && info.token, 'the session wrote its connection file');

  // Refused: a wrong token, and any browser origin even with the right token.
  const refused = (url, opts) => new Promise((res) => { const ws = new WS(url, opts); ws.on('open', () => { ws.close(); res(false); }); ws.on('error', () => res(true)); ws.on('unexpected-response', () => res(true)); });
  assert.ok(await refused(`ws://127.0.0.1:${info.port}/?token=nope`), 'wrong token refused');
  assert.ok(await refused(`ws://127.0.0.1:${info.port}/?token=${info.token}`, { origin: 'https://example.com' }), 'browser origin refused');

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
  const st = await rpc('state');
  assert.equal(st.media.length, 3, 'three images in the new project');
  const clip = st.comps[0].tracks[0].clips[0].id;
  assert.ok((await rpc('commands')).some((c) => c.name === 'effect.add' && c.args.type?.type === 'enum'));
  const fx = await rpc('run', { name: 'effect.add', args: { target: clip, type: 'rgb' } });
  await rpc('setParam', { effect: fx, key: 'rx', value: 77 });
  assert.equal((await rpc('state')).comps[0].tracks[0].clips[0].chain.find((x) => x.id === fx).params.rx, 77, 'setParam reached the project');
  await rpc('loadRecipe', { recipe: 'Landmark mesh', clip });
  assert.ok((await rpc('state')).comps[0].tracks[0].clips[0].chain.some((f) => f.type === 'tracker'), 'recipe loaded');
  const seed = (await rpc('state')).comps[0].seed;
  await rpc('trigger', { action: 'reseed' });
  assert.notEqual((await rpc('state')).comps[0].seed, seed, 'trigger reseeded');
  const img = await rpc('render', { size: 256 });
  assert.equal(Buffer.from(img.png, 'base64').subarray(1, 4).toString(), 'PNG');
  assert.equal(Math.max(img.width, img.height), 256);
  const out = join(dir, 'frame.png');
  assert.equal((await rpc('render', { size: 128, out })).path, out);
  assert.equal((await readFile(out)).subarray(1, 4).toString(), 'PNG');
  await rpc('undo');
  assert.equal((await rpc('state')).comps[0].seed, seed, 'undo works on API edits');
  await rpc('seek', { frame: 5 });
  assert.equal((await rpc('state')).frame, 0, 'seek stays inside a one-frame comp');
  const saved = join(dir, 'api');
  assert.equal((await rpc('save', { path: saved })).path, `${saved}.mosh`);
  assert.equal((await rpc('state')).dirty, false);
  assert.deepEqual((await rpc('open', { path: `${saved}.mosh` })).missing, [], 'the saved project reopens with its media');
  assert.ok((await rpc('state')).comps[0].tracks[0].clips[0].chain.some((f) => f.type === 'tracker'), 'the edits were saved');
  await assert.rejects(rpc('nope'), /Unknown method/);
  await assert.rejects(rpc('setParam', { effect: fx, key: 'nope', value: 1 }), /no param|No effect/i);
  ws.close();

  // The MCP server, through an MCP client: packages/cli's (Node), then the native one (`cli mcp`), with the same
  // tools.
  const servers = [
    ['node', process.execPath, [join(repo, 'packages/cli/bin/moshpit-mcp.mjs')]],
    ['native', exe, ['mcp']],
  ];
  const lists = {};
  for (const [label, command, args] of servers) {
    mcp = new Client({ name: 'e2e', version: '1' });
    await mcp.connect(new StdioClientTransport({ command, args, env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile } }));
    const { tools } = await mcp.listTools();
    const names = tools.map((t) => t.name);
    for (const n of ['get_state', 'render_frame', 'set_param', 'cmd_effect_add', 'cmd_clip_split', 'cmd_trigger_add']) assert.ok(names.includes(n), `${label}: tool ${n}`);
    assert.equal(tools.find((t) => t.name === 'cmd_effect_add').inputSchema.properties.type.enum.includes('rgb'), true);
    const clip2 = JSON.parse((await mcp.callTool({ name: 'get_state', arguments: {} })).content[0].text).comps[0].tracks[0].clips[0].id;
    const added = await mcp.callTool({ name: 'cmd_effect_add', arguments: { target: clip2, type: 'noise' } });
    assert.ok(!added.isError, JSON.stringify(added));
    const shot = await mcp.callTool({ name: 'render_frame', arguments: { size: 128 } });
    assert.equal(shot.content[0].type, 'image');
    assert.equal(shot.content[0].mimeType, 'image/png');
    const bad = await mcp.callTool({ name: 'set_param', arguments: { effect: 'fx_missing', key: 'rx', value: 1 } });
    assert.ok(bad.isError && /No effect/.test(bad.content[0].text), JSON.stringify(bad));
    lists[label] = tools;
    console.log(`${label}: ${tools.length} MCP tools`);
    await mcp.close();
    mcp = undefined;
  }
  // The native server offers exactly the Node one's tools, with the same schemas.
  const byName = (ts) => Object.fromEntries(ts.map((t) => [t.name, t]));
  assert.deepEqual(byName(lists.native), byName(lists.node), 'the same tools from both MCP servers');
} finally {
  await mcp?.close().catch(() => {});
  server.kill();
}
await rm(dir, { recursive: true, force: true });
console.log(`native control e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
