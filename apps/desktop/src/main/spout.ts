// Spout (Windows) and Syphon (macOS) output. Main runs a hidden offscreen window whose paint events arrive as GPU
// textures and go straight to a sender, via @napolab/texture-bridge (MIT; bundles Spout2 and Syphon, BSD: notices in
// resources/licenses). The app's page sends it each frame over a direct MessageChannel. Receivers see "Moshpit".
import { BrowserWindow, ipcMain, MessageChannelMain } from 'electron';
import { createRequire } from 'node:module';
import { join } from 'node:path';

export const SENDER_NAME = 'Moshpit';

type Bridge = {
  TextureSender: new (name: string, w: number, h: number) => { stop?(): void };
  sendTextureFromPaintEvent(sender: unknown, info: unknown): { reason?: string } | undefined;
  listSenders(): { name: string }[];
};

/** The native bridge, or null where it isn't available (another platform, or it failed to load). */
let bridge: Bridge | null | undefined;
function load(): Bridge | null {
  if (bridge !== undefined) return bridge;
  try {
    bridge = createRequire(import.meta.url)('@napolab/texture-bridge-core') as Bridge;
  } catch {
    bridge = null;
  }
  return bridge;
}

const stats = { running: false, frames: 0, dropped: 0, error: '' };
let out: BrowserWindow | null = null;

/** The hidden page: draws whatever frames arrive on its port, at their own size. */
const PAGE = `data:text/html,${encodeURIComponent(`<!doctype html><html><body style="margin:0;background:#000;overflow:hidden">
<canvas id="c" style="display:block"></canvas><script>
const c = document.getElementById('c'), x = c.getContext('2d');
addEventListener('message', (e) => {
  if (e.data !== 'moshpit-spout-port') return;
  e.ports[0].onmessage = ({ data }) => {
    if (c.width !== data.w || c.height !== data.h) { c.width = data.w; c.height = data.h; }
    x.putImageData(new ImageData(new Uint8ClampedArray(data.buf), data.w, data.h), 0, 0);
  };
});
</script></body></html>`)}`;

async function start(page: Electron.WebContents, w: number, h: number) {
  const b = load();
  if (!b) throw new Error('Spout/Syphon output isn’t available on this system.');
  stop();
  const sender = new b.TextureSender(SENDER_NAME, w, h);
  const win = (out = new BrowserWindow({
    show: false, frame: false, width: w, height: h, useContentSize: true, backgroundColor: '#000000',
    webPreferences: { offscreen: { useSharedTexture: true }, preload: join(import.meta.dirname, '../preload/spout.cjs'), sandbox: true, contextIsolation: true },
  }));
  Object.assign(stats, { running: true, frames: 0, dropped: 0, error: '' });
  win.webContents.setFrameRate(60);
  win.webContents.on('paint', (e: Electron.WebContentsPaintEventParams) => {
    const tex = e.texture;
    if (!tex) return;
    try {
      if (b.sendTextureFromPaintEvent(sender, tex.textureInfo)) stats.dropped++;
      else stats.frames++;
    } catch (err) {
      stats.error = err instanceof Error ? err.message : String(err);
    } finally {
      tex.release();
    }
  });
  win.on('closed', () => {
    if (out === win) out = null;
    stats.running = false;
    try {
      sender.stop?.();
    } catch {
      /* already stopped */
    }
  });
  await win.loadURL(PAGE);
  // A direct channel: the app's page posts frames, the hidden page draws them.
  const { port1, port2 } = new MessageChannelMain();
  win.webContents.postMessage('spout:port', null, [port2]);
  page.postMessage('spout:port', null, [port1]);
}

function stop() {
  out?.destroy();
  out = null;
  stats.running = false;
}

let registered = false;
export function registerSpout() {
  if (registered) return;
  registered = true;
  ipcMain.handle('spout:start', (e, w: number, h: number) => start(e.sender, Math.max(16, Math.round(w)), Math.max(16, Math.round(h))));
  ipcMain.handle('spout:stop', () => stop());
  ipcMain.handle('spout:resize', (_e, w: number, h: number) => out?.setContentSize(Math.max(16, Math.round(w)), Math.max(16, Math.round(h))));
  ipcMain.handle('spout:status', () => ({ ...stats, available: !!load(), senders: load()?.listSenders().map((s) => s.name) ?? [] }));
}
