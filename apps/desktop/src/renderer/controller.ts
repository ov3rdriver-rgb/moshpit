// Glue between the store, the render pool and the main process: rendering, files, export.
import { exportPresetV1, frameSize, type Frame } from '@moshpit/engine';
import type { MoshpitApi, PickedFile } from '../shared/api';
import { basename, dirname, relative, resolve } from '../shared/paths';
import { fromProject, toProject, type Doc, type MediaRef } from '../shared/project';
import { attachPool, filesToMedia, isAvailable, makeSamples, mediaBytes, registerMedia, registerVideo } from './media';
import { RenderPool, StaleRender, type Lane } from './render/pool';
import type { RawFrame, RenderOutput, RenderRequest } from './render/protocol';
import { videoFrame, type VideoFrame } from './video';
import { actions, initialDoc, isDirty, store, type StatusKind } from './store';

declare global {
  interface Window {
    moshpit: MoshpitApi;
  }
}

export const MAX_EXPORT = 8192;
/** Long side sources are decoded at for working renders (the prototype's cap). */
const WORK_CAP = 2048;
const VARIATION_SIZE = 400;

export const pool = new RenderPool();
attachPool(pool);

export const setStatus = (text: string, kind: StatusKind = '') => store.setState({ status: { text, kind } });
const errMsg = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const randomSeed = () => Math.floor(Math.random() * 999999);

/** Output size of a render: the engine's frame size from the first source's dimensions. */
export function compSize(doc: Doc, longSide: number): [number, number] {
  const s = doc.sources[0];
  return frameSize(longSide, doc.still.aspect, s && ({ width: s.width, height: s.height } as Frame));
}

export const hasVideo = (doc: Doc) => doc.sources.some((s) => s.video);

/** Supplies a video source's pixels for a comp frame at a render size. */
export type VideoGetter = (ref: MediaRef, frame: number, W: number, H: number) => Promise<VideoFrame>;

/** One-off decodes (scrubbing, stills). The proxy is used when the render is at most half the source size. */
export const singleFrames: VideoGetter = (ref, frame, W, H) =>
  videoFrame(ref, frame, W, H, store.getState().doc.timing.fps, Math.max(W, H) <= Math.max(ref.width, ref.height) / 2);

export async function buildRequest(
  doc: Doc,
  longSide: number,
  frame: number,
  png: boolean,
  getVideo: VideoGetter = singleFrames,
): Promise<RenderRequest> {
  const [W, H] = compSize(doc, longSide);
  const sources = await Promise.all(
    doc.sources.map(async (s): Promise<string | RawFrame> => {
      if (!s.video) return s.hash;
      const f = await getVideo(s, frame, W, H);
      return { width: f.width, height: f.height, data: f.data.slice().buffer };
    }),
  );
  return { still: doc.still, sources, frame, longSide, sourceCap: Math.max(WORK_CAP, longSide), flatten: true, png };
}

const render = async (doc: Doc, longSide: number, lane: Lane, png = false, frame = store.getState().frame) =>
  pool.render(await buildRequest(doc, longSide, frame, png), lane);

// ---------- monitor ----------

let monitor: HTMLCanvasElement | null = null;
let last: RenderOutput | null = null;
export function attachMonitor(c: HTMLCanvasElement | null) {
  monitor = c;
  if (c && last) draw(last);
}

export function draw(o: RenderOutput) {
  if (!monitor) return;
  monitor.width = o.width;
  monitor.height = o.height;
  monitor
    .getContext('2d')!
    .putImageData(new ImageData(new Uint8ClampedArray(o.data), o.width, o.height), 0, 0);
}

/** True while a slider is being dragged: previews render at half size, then full size on release. */
let drafting = false;
export function setDrafting(on: boolean) {
  drafting = on;
  if (!on) {
    actions.endGesture();
    scheduleRender(0);
  }
}

let timer = 0;
let generation = 0;
export function scheduleRender(delay = 60) {
  clearTimeout(timer);
  timer = window.setTimeout(renderPreview, delay);
}

async function renderPreview() {
  const { doc } = store.getState();
  if (!doc.sources.length) {
    setStatus('Add some images to start moshing.');
    return;
  }
  if (doc.sources.some((s) => !isAvailable(s))) {
    setStatus('Some sources are missing. Relink them to render.', 'err');
    return;
  }
  const { proxy, frame, playing } = store.getState();
  if (playing) return;
  const mine = ++generation,
    // Video comps preview at the proxy resolution; stills at full size, as in M1.
    full = hasVideo(doc) ? Math.round(doc.still.longSide / proxy) : doc.still.longSide;
  const long = drafting ? Math.max(256, Math.round(full / 2)) : full;
  setStatus('Rendering…', 'busy');
  try {
    const o = await render(doc, long, 'preview', false, frame);
    if (mine !== generation) return;
    last = o;
    draw(o);
    store.setState({
      notes: o.notes,
      dims: `${o.width}×${o.height}px · seed ${doc.still.seed}${long !== doc.still.longSide ? ` · preview 1/${Math.round(doc.still.longSide / long)}` : ''}`,
    });
    setStatus(`Rendered in ${Math.round(o.ms)} ms`);
  } catch (e) {
    if (e instanceof StaleRender || mine !== generation) return;
    console.error(e);
    setStatus('Render failed: ' + errMsg(e), 'err');
  }
}

/** Read a monitor pixel as #rrggbb (for colour params' "Pick from image"). */
export function pickColour(fx: number, fy: number): string | null {
  if (!monitor) return null;
  const x = Math.min(monitor.width - 1, Math.max(0, Math.floor(fx * monitor.width)));
  const y = Math.min(monitor.height - 1, Math.max(0, Math.floor(fy * monitor.height)));
  const p = monitor.getContext('2d')!.getImageData(x, y, 1, 1).data;
  return '#' + [p[0], p[1], p[2]].map((v) => v.toString(16).padStart(2, '0')).join('');
}

// ---------- seed, variations, resample ----------

export function reseed() {
  actions.setSeed(randomSeed());
}

/** Render one variation tile at a given seed, as a flattened RGBA image. */
export function renderVariation(seed: number) {
  const { doc } = store.getState();
  return render(
    { ...doc, still: { ...doc.still, seed } },
    Math.min(VARIATION_SIZE, doc.still.longSide),
    'batch',
  );
}

export async function resample() {
  const s = store.getState();
  if (!s.doc.sources.length) {
    setStatus('Add some images first.', 'err');
    return;
  }
  setStatus('Resampling…', 'busy');
  try {
    const o = await render(s.doc, s.doc.still.longSide, 'batch', true, s.frame);
    const ref = await registerMedia(new Uint8Array(o.data), `resample-${s.doc.still.seed}`, 'resample');
    const before = store.getState().doc.sources.length,
      mode = store.getState().resampleMode;
    actions.resample(ref, mode);
    setStatus(
      mode === 'add'
        ? `Added render as source ${before + 1}`
        : mode === 'first'
          ? 'Render replaced source 1'
          : 'Render is now the only source',
    );
  } catch (e) {
    setStatus('Resample failed: ' + errMsg(e), 'err');
  }
}

// ---------- sources ----------

type Incoming = PickedFile | { kind: 'image'; name: string; bytes: Uint8Array; path?: string };

export async function addFiles(files: Incoming[]) {
  if (!files.length) return;
  const videos = files.filter((f) => f.kind === 'video');
  // One video per clip until the timeline (M3) gives each source its own in-point.
  const already = store.getState().doc.sources.some((s) => s.video);
  const accepted = files.filter((f) => f.kind !== 'video' || (!already && f === videos[0]));
  const { refs, failed } = await filesToMedia(accepted);
  if (refs.length) actions.addSources(refs);
  for (const r of refs) if (r.video) prepareVideo(r);
  if (failed.length) setStatus(`Could not read ${failed.join(', ')}. Try exporting it as JPG, PNG or MP4.`, 'err');
  else if (accepted.length < files.length) setStatus('A clip takes one video for now; the timeline (M3) will allow more.', 'err');
}

/** Filmstrip and proxy for a video source, made in the background. */
export function prepareVideo(ref: MediaRef) {
  if (!ref.video || !ref.path) return;
  const { hash } = ref;
  window.moshpit.videoFilmstrip(ref.path, ref.video.duration).then(
    (png) => {
      const url = URL.createObjectURL(new Blob([png as BlobPart], { type: 'image/png' }));
      store.setState((s) => ({ strips: { ...s.strips, [hash]: url } }));
    },
    (e) => console.error(e),
  );
  window.moshpit.videoProxy(ref.path, hash, ref.video.duration).then(
    () => store.setState((s) => ({ proxyProgress: { ...s.proxyProgress, [hash]: 1 } })),
    (e) => setStatus('Could not make a proxy: ' + errMsg(e), 'err'),
  );
}

export async function addImagesDialog() {
  await addFiles(await window.moshpit.openMedia(true));
}

/** Files dropped or pasted into the window. Dropped files have paths; pasted image data is stored like a resample. */
export async function addBrowserFiles(list: FileList | File[]) {
  const all = [...list].map((f) => ({ f, path: window.moshpit.pathForFile(f) }));
  const onDisk = all.filter((x) => x.path).map((x) => x.path);
  const pasted = all.filter((x) => !x.path && x.f.type.startsWith('image/')).map((x) => x.f);
  if (!onDisk.length && !pasted.length) {
    setStatus('Those files are not images or videos.', 'err');
    return;
  }
  let picked: PickedFile[] = [];
  if (onDisk.length) {
    try {
      picked = await window.moshpit.readMedia(onDisk);
    } catch (e) {
      setStatus(errMsg(e), 'err');
    }
  }
  const fromPaste = await Promise.all(
    pasted.map(async (f) => ({ kind: 'image' as const, name: f.name || 'pasted.png', bytes: new Uint8Array(await f.arrayBuffer()) })),
  );
  await addFiles([...picked, ...fromPaste]);
}

export async function relink(ref: MediaRef) {
  const [f] = await window.moshpit.openMedia(false);
  if (!f) return;
  try {
    const nr = f.kind === 'video' ? registerVideo(f) : await registerMedia(f.bytes, f.name, 'file', f.path);
    actions.relinkSource(ref.id, { ...nr, ...(ref.in ? { in: ref.in } : {}) });
    prepareVideo(nr);
  } catch (e) {
    setStatus(`Could not read ${f.name}: ${errMsg(e)}`, 'err');
  }
}

// ---------- export ----------

export async function exportPng() {
  const s = store.getState(),
    long = Math.min(MAX_EXPORT, s.exportSize || s.doc.still.longSide);
  if (!s.doc.sources.length) {
    setStatus('Add some images first.', 'err');
    return;
  }
  setStatus(`Rendering ${long}px for export…`, 'busy');
  try {
    const o = await render(s.doc, long, 'batch', true, s.frame);
    const p = await window.moshpit.savePng(`moshpit-${s.doc.still.seed}.png`, new Uint8Array(o.data));
    setStatus(p ? `Exported ${o.width}×${o.height} to ${basename(p)}` : 'Export cancelled');
  } catch (e) {
    setStatus('Export failed: ' + errMsg(e), 'err');
  }
}

// ---------- presets ----------

export async function exportPreset() {
  const { still } = store.getState().doc;
  const p = await window.moshpit.savePreset(
    `moshpit-preset-${still.seed}.json`,
    JSON.stringify(exportPresetV1(still), null, 2),
  );
  if (p) setStatus('Saved preset ' + basename(p));
}

export async function importPreset() {
  const f = await window.moshpit.openPreset();
  if (!f) return;
  try {
    actions.importPreset(JSON.parse(f.text));
    setStatus('Loaded preset ' + f.name);
  } catch (e) {
    setStatus(errMsg(e) || 'That file is not a Moshpit preset.', 'err');
  }
}

// ---------- projects ----------

const MEDIA_DIR = (projectPath: string) => basename(projectPath).replace(/\.mosh$/i, '') + '.media';

export async function saveProject(saveAs = false) {
  const s = store.getState();
  let path = s.projectPath;
  if (!path || saveAs) path = await window.moshpit.pickProjectPath(path ? basename(path) : 'Untitled.mosh');
  if (!path) return false;
  if (!/\.mosh$/i.test(path)) path += '.mosh';
  const dir = dirname(path),
    embedded: { rel: string; bytes: Uint8Array }[] = [];
  // Samples and resamples have no file of their own: write them next to the project, named by hash.
  const sources = s.doc.sources.map((m) => {
    if (m.origin === 'file' && m.path) return m;
    const rel = `${MEDIA_DIR(path!)}/${m.hash.slice(0, 16)}.png`;
    const bytes = mediaBytes(m.hash);
    if (bytes) embedded.push({ rel, bytes });
    return { ...m, path: resolve(dir, rel) };
  });
  const doc = { ...s.doc, sources };
  try {
    await window.moshpit.writeProject(
      path,
      JSON.stringify(
        toProject(doc, (abs) => relative(dir, abs)),
        null,
        2,
      ),
      embedded,
    );
    store.setState({ doc, saved: doc, projectPath: path });
    setStatus('Saved ' + basename(path));
    return true;
  } catch (e) {
    setStatus('Save failed: ' + errMsg(e), 'err');
    return false;
  }
}

async function confirmDiscard() {
  return !isDirty(store.getState()) || window.confirm('This project has unsaved changes. Discard them?');
}

export async function newProject() {
  if (!(await confirmDiscard())) return;
  const doc = initialDoc();
  doc.sources = await makeSamples();
  actions.load(doc, null);
  setStatus('New project');
}

export async function openProjectDialog() {
  if (!(await confirmDiscard())) return;
  const f = await window.moshpit.openProject();
  if (f) await loadProject(f.path, f.text);
}

export async function openProjectPath(path: string) {
  if (!(await confirmDiscard())) return;
  try {
    await loadProject(path, await window.moshpit.readText(path));
  } catch (e) {
    setStatus('Could not open project: ' + errMsg(e), 'err');
  }
}

async function loadProject(path: string, text: string) {
  const dir = dirname(path);
  let doc: Doc;
  try {
    doc = fromProject(text, (rel) => resolve(dir, rel));
  } catch (e) {
    setStatus(errMsg(e), 'err');
    return;
  }
  const missing: string[] = [];
  for (const m of doc.sources) {
    if (isAvailable(m)) continue;
    if (m.video) {
      let f: PickedFile | undefined;
      try {
        [f] = m.path ? await window.moshpit.readMedia([m.path]) : [];
      } catch {
        f = undefined;
      }
      if (f?.kind === 'video') {
        registerVideo(f);
        prepareVideo(m);
      } else missing.push(m.name);
      continue;
    }
    const bytes = m.path ? await window.moshpit.readFile(m.path) : null;
    if (!bytes) {
      missing.push(m.name);
      continue;
    }
    try {
      await registerMedia(bytes, m.name, m.origin, m.path);
    } catch {
      missing.push(m.name);
    }
  }
  actions.load(doc, path);
  setStatus(
    missing.length
      ? `Missing media: ${missing.join(', ')}. Click a source to relink it.`
      : 'Opened ' + basename(path),
    missing.length ? 'err' : '',
  );
}

// ---------- boot ----------

let booted = false;
export async function boot() {
  if (booted) return;
  booted = true;
  store.subscribe((s, prev) => {
    if (s.doc !== prev.doc) scheduleRender(drafting ? 0 : 60);
    if (s.doc !== prev.doc || s.saved !== prev.saved || s.projectPath !== prev.projectPath) syncTitle();
  });
  syncTitle();
  window.moshpit.onProxyProgress((hash, f) => store.setState((st) => ({ proxyProgress: { ...st.proxyProgress, [hash]: f } })));
  const samples = await makeSamples();
  // A project opened at launch may have arrived while the samples were generating.
  const s = store.getState();
  if (s.projectPath || s.doc.sources.length) return;
  const doc = { ...s.doc, sources: samples };
  store.setState({ doc, saved: doc });
}

function syncTitle() {
  const s = store.getState(),
    dirty = isDirty(s);
  window.moshpit.setTitle(
    `${s.projectPath ? basename(s.projectPath) : 'Untitled'}${dirty ? ' •' : ''} — Moshpit`,
    dirty,
  );
}
