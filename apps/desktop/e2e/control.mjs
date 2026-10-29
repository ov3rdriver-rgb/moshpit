// End-to-end control API and MCP server: the token and origin checks, the JSON-RPC methods against the running app
// (commands, setParam, loadRecipe, trigger, render, undo), then the MCP server through a real MCP client.
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { _electron as electron } from 'playwright';
import WS from 'ws';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const repo = join(root, '../..');
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-control-'));
const controlFile = join(dir, 'control.json');
const packaged = process.env.MOSHPIT_EXE;
const t0 = Date.now();
const app = await electron.launch({ ...(packaged ? { executablePath: packaged } : {}), args: packaged ? [] : [root], env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_CONTROL_FILE: controlFile } });
const sdk = createRequire(join(repo, 'packages/cli/package.json'));
const { Client } = await import(pathToFileURL(sdk.resolve('@modelcontextprotocol/sdk/client/index.js')).href);
const { StdioClientTransport } = await import(pathToFileURL(sdk.resolve('@modelcontextprotocol/sdk/client/stdio.js')).href);
let mcp;
try {
  const page = await app.firstWindow();
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  let info;
  for (let i = 0; i < 50 && !info; i++) info = await readFile(controlFile, 'utf8').then(JSON.parse).catch(() => new Promise((r) => setTimeout(r, 100)));
  assert.ok(info?.port && info.token, 'the app wrote its connection file');

  // Refused: a wrong token, and any browser origin even with the right token.
  const refused = (url, opts) => new Promise((res) => { const ws = new WS(url, opts); ws.on('open', () => { ws.close(); res(false); }); ws.on('error', () => res(true)); ws.on('unexpected-response', () => res(true)); });
  assert.ok(await refused(`ws://127.0.0.1:${info.port}/?token=nope`), 'wrong token refused');
  assert.ok(await refused(`ws://127.0.0.1:${info.port}/?token=${info.token}`, { origin: 'https://example.com' }), 'browser origin refused');

  // The JSON-RPC methods.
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
  const clip = st.comps[0].tracks[0].clips[0].id;
  assert.ok((await rpc('commands')).some((c) => c.name === 'effect.add' && c.args.type?.type === 'enum'));
  const fx = await rpc('run', { name: 'effect.add', args: { target: clip, type: 'rgb' } });
  await rpc('setParam', { effect: fx, key: 'rx', value: 77 });
  assert.equal(await page.evaluate((f) => window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.find((x) => x.id === f).params.rx, fx), 77, 'setParam reached the app');
  await rpc('loadRecipe', { recipe: 'Landmark mesh', clip });
  assert.ok((await rpc('state')).comps[0].tracks[0].clips[0].chain.some((f) => f.type === 'tracker'), 'recipe loaded');
  const seed = (await rpc('state')).comps[0].seed;
  await rpc('trigger', { action: 'reseed' });
  assert.notEqual((await rpc('state')).comps[0].seed, seed, 'trigger reseeded');
  const img = await rpc('render', { size: 256 });
  assert.equal(Buffer.from(img.png, 'base64').subarray(1, 4).toString(), 'PNG');
  assert.equal(Math.max(img.width, img.height), 256);
  await rpc('undo');
  assert.equal((await rpc('state')).comps[0].seed, seed, 'undo works on API edits');
  await assert.rejects(rpc('nope'), /Unknown method/);
  await assert.rejects(rpc('setParam', { effect: fx, key: 'nope', value: 1 }), /no param|No effect/i);
  ws.close();

  // The MCP server, through an MCP client.
  mcp = new Client({ name: 'e2e', version: '1' });
  await mcp.connect(new StdioClientTransport({ command: process.execPath, args: [join(repo, 'packages/cli/bin/moshpit-mcp.mjs')], env: { ...process.env, MOSHPIT_CONTROL_FILE: controlFile } }));
  const { tools } = await mcp.listTools();
  const names = tools.map((t) => t.name);
  for (const n of ['get_state', 'render_frame', 'set_param', 'cmd_effect_add', 'cmd_clip_split', 'cmd_trigger_add']) assert.ok(names.includes(n), `tool ${n}`);
  assert.equal(tools.find((t) => t.name === 'cmd_effect_add').inputSchema.properties.type.enum.includes('rgb'), true);
  const added = await mcp.callTool({ name: 'cmd_effect_add', arguments: { target: clip, type: 'noise' } });
  assert.ok(!added.isError, JSON.stringify(added));
  const shot = await mcp.callTool({ name: 'render_frame', arguments: { size: 128 } });
  assert.equal(shot.content[0].type, 'image');
  assert.equal(shot.content[0].mimeType, 'image/png');
  const bad = await mcp.callTool({ name: 'set_param', arguments: { effect: 'fx_missing', key: 'rx', value: 1 } });
  assert.ok(bad.isError && /No effect/.test(bad.content[0].text), JSON.stringify(bad));
  console.log(`${tools.length} MCP tools`);
} finally {
  await mcp?.close().catch(() => {});
  await app.close();
}
await rm(dir, { recursive: true, force: true });
console.log(`control e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
