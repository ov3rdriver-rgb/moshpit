import { contextBridge, ipcRenderer, webUtils, type IpcRendererEvent } from 'electron';
import type { MenuCommand, MoshpitApi } from '../shared/api';

const on = <T>(channel: string, fn: (v: T) => void) => {
  const h = (_e: IpcRendererEvent, v: T) => fn(v);
  ipcRenderer.on(channel, h);
  return () => {
    ipcRenderer.removeListener(channel, h);
  };
};

const api: MoshpitApi = {
  platform: process.platform,
  openMedia: (multi) => ipcRenderer.invoke('open-media', multi),
  readMedia: (paths) => ipcRenderer.invoke('read-media', paths),
  pathForFile: (file) => webUtils.getPathForFile(file),
  videoFilmstrip: (path, duration) => ipcRenderer.invoke('video:filmstrip', path, duration),
  audioPrepare: (path, hash) => ipcRenderer.invoke('audio:prepare', path, hash),
  videoProxy: (path, hash, duration) => ipcRenderer.invoke('video:proxy', path, hash, duration),
  onProxyProgress: (fn) => {
    const h = (_e: IpcRendererEvent, hash: string, f: number) => fn(hash, f);
    ipcRenderer.on('proxy-progress', h);
    return () => {
      ipcRenderer.removeListener('proxy-progress', h);
    };
  },
  videoFrame: (req) => ipcRenderer.invoke('video:frame', req),
  videoStream: (req, id) => {
    const { port1, port2 } = new MessageChannel();
    ipcRenderer.postMessage('video:stream', req, [port1]);
    // The preload has no DOM types; this is the page's window.postMessage.
    (globalThis as unknown as { postMessage(m: unknown, origin: string, t: unknown[]): void }).postMessage({ moshpitStream: id }, '*', [port2]);
  },
  pickExportPath: (name, ext) => ipcRenderer.invoke('export:pick', name, ext),
  resamplePath: (name) => ipcRenderer.invoke('resample:path', name),
  codecMosh: (name, o) => ipcRenderer.invoke('mosh:codec', name, o),
  exportStart: (id, o) => ipcRenderer.invoke('export:start', id, o),
  exportFrame: (id, rgba) => ipcRenderer.invoke('export:frame', id, rgba),
  exportEnd: (id) => ipcRenderer.invoke('export:end', id),
  exportCancel: (id) => ipcRenderer.invoke('export:cancel', id),
  openProject: () => ipcRenderer.invoke('open-project'),
  readFile: (p) => ipcRenderer.invoke('read-file', p),
  readText: (p) => ipcRenderer.invoke('read-text', p),
  pickProjectPath: (name) => ipcRenderer.invoke('pick-project-path', name),
  writeProject: (p, text, embedded) => ipcRenderer.invoke('write-project', p, text, embedded),
  savePng: (name, bytes) => ipcRenderer.invoke('save-png', name, bytes),
  savePreset: (name, text) => ipcRenderer.invoke('save-preset', name, text),
  openPreset: () => ipcRenderer.invoke('open-preset'),
  setTitle: (title, dirty) => ipcRenderer.send('set-title', title, dirty),
  autosaveWrite: (key, text) => ipcRenderer.invoke('autosave-write', key, text),
  autosaveClear: (key) => ipcRenderer.invoke('autosave-clear', key),
  autosaveList: () => ipcRenderer.invoke('autosave-list'),
  onMenu: (fn) => on<MenuCommand>('menu', fn),
  onOpenPath: (fn) => on<string>('open-path', fn),
  quiet: process.argv.includes('--moshpit-quiet') || process.argv.includes('--moshpit-cli'),
  recover: process.argv.includes('--moshpit-recover'),
  workers: Number(process.argv.find((a) => a.startsWith('--moshpit-workers='))?.slice(18)) || 0,
  cliJob: () => (process.argv.includes('--moshpit-cli') ? ipcRenderer.invoke('cli:job') : Promise.resolve(null)),
  cliLog: (line) => ipcRenderer.send('cli:log', line),
  cliWrite: (path, bytes) => ipcRenderer.invoke('cli:write', path, bytes),
  cliImages: (dir) => ipcRenderer.invoke('cli:images', dir),
  cliWaitChange: (paths) => ipcRenderer.invoke('cli:wait-change', paths),
  cliDone: (code, message) => ipcRenderer.send('cli:done', code, message),
  onControlCall: (fn) => {
    const h = (_e: unknown, id: number, method: string, params: Record<string, unknown>) => fn(id, method, params);
    ipcRenderer.on('control:call', h);
    return () => ipcRenderer.off('control:call', h);
  },
  controlReply: (id, ok, value) => ipcRenderer.send('control:reply', id, ok, value),
  onOscMessage: (fn) => {
    const h = (_e: unknown, address: string, args: (number | string | boolean)[]) => fn(address, args);
    ipcRenderer.on('osc:message', h);
    return () => ipcRenderer.off('osc:message', h);
  },
  oscStatus: () => ipcRenderer.invoke('osc:status'),
  displays: () => ipcRenderer.invoke('perform:displays'),
  setOutputDisplay: (id) => ipcRenderer.invoke('perform:display', id),
  spoutStatus: () => ipcRenderer.invoke('spout:status'),
  spoutStart: (w, h) => ipcRenderer.invoke('spout:start', w, h),
  spoutStop: () => ipcRenderer.invoke('spout:stop'),
  spoutResize: (w, h) => ipcRenderer.invoke('spout:resize', w, h),
  saveBugReport: (files) => ipcRenderer.invoke('bug:save', files),
};

contextBridge.exposeInMainWorld('moshpit', api);

// The Spout/Syphon frame channel (main/spout.ts): hand the page its end.
ipcRenderer.on('spout:port', (e) => (globalThis as unknown as { postMessage(m: string, o: string, t: unknown[]): void }).postMessage('moshpit-spout-port', '*', e.ports));
