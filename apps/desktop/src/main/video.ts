// Video I/O for the renderer: probing, frames (single and streamed), proxies and export encoders.
import {
  codecMosh, decodeFrame, Encoder, filmstrip, FrameReader, makeProxy, probe, quickHash, setFfmpegDir,
  type CodecMoshParams, type DecodeOptions, type EncodeOptions,
} from '@moshpit/media';
import { app, ipcMain, type MessagePortMain, type WebContents } from 'electron';
import { existsSync } from 'node:fs';
import { mkdir, rename } from 'node:fs/promises';
import { join } from 'node:path';
import type { ProbeResult, StreamMsg, StreamRequest } from '../shared/api';

export const VIDEO_EXT = ['mp4', 'mov', 'm4v', 'webm', 'mkv', 'avi', 'gif'];

export const ffmpegLicenceDir = () =>
  app.isPackaged
    ? join(process.resourcesPath, 'ffmpeg')
    : join(app.getAppPath(), 'resources/ffmpeg', `${process.platform}-${process.arch}`);

export function initFfmpeg() {
  setFfmpegDir(ffmpegLicenceDir());
}

export async function probeVideo(path: string): Promise<ProbeResult> {
  const [info, hash] = await Promise.all([probe(path), quickHash(path)]);
  return { info, hash };
}

const proxyDir = () => join(app.getPath('userData'), 'proxies');
const proxyPath = (hash: string) => join(proxyDir(), `${hash.slice(0, 24)}.mov`);
const making = new Map<string, Promise<string>>();

/** All-intra half-size proxy, cached per content hash in the app's data folder. */
function ensureProxy(path: string, hash: string, duration: number, sender: WebContents): Promise<string> {
  const out = proxyPath(hash);
  if (existsSync(out)) return Promise.resolve(out);
  let job = making.get(hash);
  if (!job) {
    job = (async () => {
      await mkdir(proxyDir(), { recursive: true });
      const tmp = out + '.part.mov';
      await makeProxy(path, tmp, 0.5, (s) => {
        if (!sender.isDestroyed()) sender.send('proxy-progress', hash, duration ? Math.min(1, s / duration) : 0);
      });
      await rename(tmp, out);
      return out;
    })().finally(() => making.delete(hash));
    making.set(hash, job);
  }
  return job;
}

/** The file to decode from: the proxy when asked for and ready, otherwise the original. */
const sourceFor = (req: { path: string; hash: string; useProxy: boolean }) =>
  req.useProxy && existsSync(proxyPath(req.hash)) ? proxyPath(req.hash) : req.path;

/** Streams frames over a MessagePort. The renderer grants credits; one frame is sent per credit. */
function serveStream(port: MessagePortMain, req: StreamRequest) {
  const opts: DecodeOptions = { width: req.width, height: req.height, fps: req.fps, start: req.start, count: req.count };
  const reader = new FrameReader(sourceFor(req), opts, 4);
  readers.add(reader);
  let credits = 0, index = req.start, wake: (() => void) | null = null, open = true;
  // MessagePortMain can't transfer ArrayBuffers, so frames are copied (fine at preview sizes).
  const send = (m: StreamMsg) => {
    try {
      port.postMessage(m);
    } catch {
      open = false;
    }
  };
  port.on('message', (e) => {
    const m = e.data as { credits?: number; close?: boolean };
    if (m.close) { open = false; reader.close(); port.close(); }
    if (m.credits) { credits += m.credits; wake?.(); }
  });
  port.on('close', () => {
    open = false;
    reader.close();
    readers.delete(reader);
  });
  port.start();
  (async () => {
    try {
      for await (const f of reader) {
        while (open && credits <= 0) await new Promise<void>((r) => (wake = r));
        if (!open) break;
        credits--;
        send({ t: 'frame', index: index++, data: f });
      }
      if (open) send({ t: 'end', index });
    } catch (e) {
      if (open) send({ t: 'error', message: e instanceof Error ? e.message : String(e) });
    }
  })();
}

const encoders = new Map<number, Encoder>();

/** Running stream readers, so a reload or quit can stop every ffmpeg they started. */
const readers = new Set<FrameReader>();
export function stopAllStreams() {
  for (const r of readers) r.close();
  readers.clear();
}

/** One-off decodes are capped (each is an ffmpeg process); the rest wait their turn. */
const MAX_DECODES = 2;
let activeDecodes = 0;
const waitingDecodes: (() => void)[] = [];
async function limitDecodes<T>(fn: () => Promise<T>): Promise<T> {
  if (activeDecodes >= MAX_DECODES) await new Promise<void>((r) => waitingDecodes.push(r));
  activeDecodes++;
  try {
    return await fn();
  } finally {
    activeDecodes--;
    waitingDecodes.shift()?.();
  }
}

export function registerVideoIpc() {
  ipcMain.handle('video:probe', (_e, path: string) => probeVideo(path));
  ipcMain.handle('video:filmstrip', (_e, path: string, duration: number) => filmstrip(path, duration, 16, 40));
  ipcMain.handle('video:proxy', (e, path: string, hash: string, duration: number) =>
    ensureProxy(path, hash, duration, e.sender).then(() => true),
  );
  ipcMain.handle('video:frame', (_e, req: StreamRequest) => {
    // Scrubbing an original before its proxy exists: the exact frame of a long-GOP file can take seconds (a whole
    // GOP decodes); the nearest earlier keyframe comes back at once and the proxy makes it exact later.
    const src = sourceFor(req), fast = !!req.fast && req.useProxy && src === req.path;
    return limitDecodes(() => decodeFrame(src, { width: req.width, height: req.height, fps: req.fps, start: req.start, fast }));
  });
  ipcMain.on('video:stream', (e, req: StreamRequest) => serveStream(e.ports[0], req));

  ipcMain.handle('resample:path', async (_e, name: string) => {
    const dir = join(app.getPath('userData'), 'resamples');
    await mkdir(dir, { recursive: true });
    return join(dir, `${name.replace(/[^\w.-]+/g, '_')}-${Date.now().toString(36)}.mov`);
  });
  // Codec datamosh into the app's cache (copied next to the project on save, like resamples).
  ipcMain.handle('mosh:codec', async (_e, name: string, o: CodecMoshParams) => {
    const dir = join(app.getPath('userData'), 'moshes');
    await mkdir(dir, { recursive: true });
    const out = join(dir, `${name.replace(/[^\w.-]+/g, '_')}-${Date.now().toString(36)}.mov`);
    await codecMosh(o, out);
    return out;
  });
  ipcMain.handle('export:start', (_e, id: number, o: EncodeOptions) => {
    encoders.set(id, new Encoder(o));
  });
  ipcMain.handle('export:frame', (_e, id: number, frame: Uint8Array) => encoders.get(id)?.write(frame));
  ipcMain.handle('export:end', async (_e, id: number) => {
    const enc = encoders.get(id);
    encoders.delete(id);
    await enc?.end();
  });
  ipcMain.handle('export:cancel', async (_e, id: number) => {
    const enc = encoders.get(id);
    encoders.delete(id);
    await enc?.cancel();
  });
}

export async function cancelAllExports() {
  await Promise.all([...encoders.values()].map((e) => e.cancel()));
  encoders.clear();
}
