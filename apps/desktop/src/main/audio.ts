// Audio for the renderer: a cached FLAC playback copy (served over moshpit-media://) and cached analysis + peaks.
import { analyze, decodeMono, makePlaybackCopy, peaks, probeAudio, quickHash } from '@moshpit/media';
import { app, ipcMain, net, protocol } from 'electron';
import { existsSync } from 'node:fs';
import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import type { AudioData } from '../shared/api';

export const AUDIO_EXT = ['wav', 'mp3', 'flac', 'aif', 'aiff', 'm4a', 'aac', 'ogg', 'opus'];
export const MEDIA_SCHEME = 'moshpit-media';

/** Must run before the app is ready: lets the renderer fetch (and Web Audio decode) cached audio. */
export function registerMediaScheme() {
  protocol.registerSchemesAsPrivileged([{ scheme: MEDIA_SCHEME, privileges: { standard: true, secure: true, supportFetchAPI: true, stream: true, corsEnabled: true } }]);
}

const dir = (name: string) => join(app.getPath('userData'), name);
const flacPath = (hash: string) => join(dir('audio'), `${hash.slice(0, 24)}.flac`);
const dataPath = (hash: string) => join(dir('analysis'), `${hash.slice(0, 24)}.json`);

/** The MediaPipe models and WASM (tools/models/fetch.mjs): bundled resources when packaged, else the repo's. */
const modelsDir = () => (app.isPackaged ? join(process.resourcesPath, 'models') : join(app.getAppPath(), 'resources/models'));
const MODEL_TYPES: Record<string, string> = { '.task': 'application/octet-stream', '.tflite': 'application/octet-stream', '.wasm': 'application/wasm', '.js': 'text/javascript' };

/** Serve moshpit-media://audio/<hash> from the playback cache, and moshpit-media://models/<file> (vision models). */
export function handleMediaScheme() {
  protocol.handle(MEDIA_SCHEME, async (req) => {
    const u = new URL(req.url);
    if (u.host === 'models') {
      const rel = decodeURIComponent(u.pathname.replace(/^\//, ''));
      const ext = rel.slice(rel.lastIndexOf('.'));
      if (!/^(wasm\/)?[\w.-]+$/.test(rel) || !MODEL_TYPES[ext]) return new Response('Not found', { status: 404 });
      const f = join(modelsDir(), rel);
      if (!existsSync(f)) return new Response('Model missing: run `pnpm models`', { status: 404 });
      const res = await net.fetch(pathToFileURL(f).toString());
      return new Response(res.body, { status: res.status, headers: { 'content-type': MODEL_TYPES[ext], 'access-control-allow-origin': '*' } });
    }
    const hash = u.pathname.replace(/^\//, '');
    if (u.host !== 'audio' || !/^[\w-]+$/.test(hash)) return new Response('Not found', { status: 404 });
    const f = flacPath(hash);
    if (!existsSync(f)) return new Response('Not ready', { status: 404 });
    // The page (file:// or the dev server) fetches across origins, so say it may.
    const res = await net.fetch(pathToFileURL(f).toString());
    return new Response(res.body, { status: res.status, headers: { 'content-type': 'audio/flac', 'access-control-allow-origin': '*' } });
  });
}

export async function probeAudioFile(path: string) {
  const [info, hash] = await Promise.all([probeAudio(path), quickHash(path)]);
  return { info, hash };
}

const preparing = new Map<string, Promise<AudioData>>();

/** Make (or find) the playback copy, analysis and waveform peaks for a file's audio. */
function prepare(path: string, hash: string): Promise<AudioData> {
  let job = preparing.get(hash);
  if (!job) {
    job = (async () => {
      await Promise.all([mkdir(dir('audio'), { recursive: true }), mkdir(dir('analysis'), { recursive: true })]);
      const flac = flacPath(hash);
      if (!existsSync(flac)) {
        await makePlaybackCopy(path, flac + '.part.flac');
        await rename(flac + '.part.flac', flac);
      }
      const cached = dataPath(hash);
      if (existsSync(cached)) {
        try {
          const old = JSON.parse(await readFile(cached, 'utf8')) as Omit<AudioData, 'url'>;
          // An analysis from before key detection is remade.
          if (old.analysis?.key) return { ...old, url: `${MEDIA_SCHEME}://audio/${hash.slice(0, 24)}` };
        } catch {
          /* re-analyse a damaged cache */
        }
      }
      const rate = 22050, pcm = await decodeMono(path, rate);
      const data = { analysis: analyze(pcm, rate), peaks: peaks(pcm, rate, 100) };
      await writeFile(cached, JSON.stringify(data));
      return { ...data, url: `${MEDIA_SCHEME}://audio/${hash.slice(0, 24)}` };
    })().finally(() => preparing.delete(hash));
    preparing.set(hash, job);
  }
  return job;
}

export function registerAudioIpc() {
  ipcMain.handle('audio:prepare', (_e, path: string, hash: string) => prepare(path, hash));
}
