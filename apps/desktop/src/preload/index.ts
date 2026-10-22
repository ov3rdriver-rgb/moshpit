import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';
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
  openImages: (multi) => ipcRenderer.invoke('open-images', multi),
  openProject: () => ipcRenderer.invoke('open-project'),
  readFile: (p) => ipcRenderer.invoke('read-file', p),
  readText: (p) => ipcRenderer.invoke('read-text', p),
  pickProjectPath: (name) => ipcRenderer.invoke('pick-project-path', name),
  writeProject: (p, text, embedded) => ipcRenderer.invoke('write-project', p, text, embedded),
  savePng: (name, bytes) => ipcRenderer.invoke('save-png', name, bytes),
  savePreset: (name, text) => ipcRenderer.invoke('save-preset', name, text),
  openPreset: () => ipcRenderer.invoke('open-preset'),
  setTitle: (title, dirty) => ipcRenderer.send('set-title', title, dirty),
  onMenu: (fn) => on<MenuCommand>('menu', fn),
  onOpenPath: (fn) => on<string>('open-path', fn),
};

contextBridge.exposeInMainWorld('moshpit', api);
