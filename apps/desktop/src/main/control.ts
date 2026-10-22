// The control API: a local WebSocket JSON-RPC 2.0 server, so scripts, Ableton/TouchDesigner bridges and the MCP
// server (packages/cli) can drive the app. It listens on 127.0.0.1 only, needs the token from the connection file
// (~/.moshpit/control.json), and refuses browser pages (any request with an Origin), so a website can't reach it.
// Calls go to the renderer, which runs them through the same undoable command layer as the UI.
import { app, ipcMain, type BrowserWindow } from 'electron';
import { randomBytes } from 'node:crypto';
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { WebSocketServer, type WebSocket } from 'ws';

/** Where the app writes its port and token (MOSHPIT_CONTROL_FILE overrides it, for tests). */
export const controlFile = () => process.env.MOSHPIT_CONTROL_FILE ?? join(homedir(), '.moshpit', 'control.json');

type Rpc = { jsonrpc?: string; id?: number | string | null; method?: string; params?: Record<string, unknown> };

export function startControl(getWin: () => BrowserWindow | null) {
  const token = randomBytes(24).toString('hex');
  const pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void }>();
  let nextId = 1;
  ipcMain.on('control:reply', (_e, id: number, ok: boolean, value: unknown) => {
    const p = pending.get(id);
    if (!p) return;
    pending.delete(id);
    if (ok) p.resolve(value);
    else p.reject(new Error(String(value)));
  });

  /** Ask the renderer to run a method, with a time limit. */
  const call = (method: string, params: Record<string, unknown>) =>
    new Promise<unknown>((resolve, reject) => {
      const win = getWin();
      if (!win || win.webContents.isLoading()) return reject(new Error('The app is still starting.'));
      const id = nextId++;
      pending.set(id, { resolve, reject });
      win.webContents.send('control:call', id, method, params);
      setTimeout(() => {
        if (pending.delete(id)) reject(new Error(`${method} timed out.`));
      }, method === 'render' ? 120_000 : 30_000);
    });

  const wss = new WebSocketServer({
    host: '127.0.0.1',
    port: Number(process.env.MOSHPIT_CONTROL_PORT ?? 0),
    // No browser origins, and the token must match.
    verifyClient: ({ origin, req }: { origin?: string; req: { url?: string } }) => !origin && new URL(req.url ?? '/', 'http://x').searchParams.get('token') === token,
  });
  wss.on('listening', () => {
    const port = (wss.address() as { port: number }).port, file = controlFile();
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, JSON.stringify({ port, token, pid: process.pid }, null, 2), { mode: 0o600 });
  });
  wss.on('connection', (ws: WebSocket) => {
    ws.on('message', async (data) => {
      let msg: Rpc;
      try {
        msg = JSON.parse(String(data));
      } catch {
        return ws.send(JSON.stringify({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } }));
      }
      const reply = (body: object) => msg.id !== undefined && ws.send(JSON.stringify({ jsonrpc: '2.0', id: msg.id, ...body }));
      if (!msg.method) return reply({ error: { code: -32600, message: 'Invalid request: no method.' } });
      try {
        let result = await call(msg.method, msg.params ?? {});
        // Renders come back as PNG bytes: write them where asked, or return them as base64.
        if (msg.method === 'render' && result && typeof result === 'object' && 'png' in result) {
          const r = result as { png: Uint8Array; width: number; height: number }, out = msg.params?.out;
          if (typeof out === 'string') {
            await writeFile(out, r.png);
            result = { path: out, width: r.width, height: r.height };
          } else result = { width: r.width, height: r.height, png: Buffer.from(r.png).toString('base64') };
        }
        reply({ result: result ?? null });
      } catch (e) {
        reply({ error: { code: -32000, message: e instanceof Error ? e.message : String(e) } });
      }
    });
  });
  app.on('will-quit', () => {
    wss.close();
    rmSync(controlFile(), { force: true });
  });
}
