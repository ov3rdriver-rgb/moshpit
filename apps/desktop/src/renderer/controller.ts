// Glue between the store, the render pool and the main process: rendering, media, files, presets.
import { compSize as engineCompSize, defaults, exportPresetV1, framesNeeded, GENERATORS, generatorHash, type Comp, type MediaItem, type Still, type VideoNeed, graphHistory, historyNeeded, carriesState } from '@moshpit/engine';
import { fromFile, frozenTrackOf, locateClip, newProject, toFile, type Project } from '@moshpit/project';
import type { EmbeddedMedia, MoshpitApi, PickedFile } from '../shared/api';
import { basename, dirname, relative, resolve } from '../shared/paths';
import { audioData, prepareAudio } from './audio';
import { attachPool, filesToMedia, isAvailable, mediaBytes, newMediaId, registerAudio, registerMedia, registerVideo } from './media';
import { makeSamples } from './samples';
import { RenderPool, StaleRender, type Lane } from './render/pool';
import type { RawFrame, RenderOutput, RenderRequest } from './render/protocol';
import { actions, currentClip, currentComp, isDirty, store, visibleTracks, type AppState, type StatusKind } from './store';
import { decodeNeed, proxyOk } from './video';
import { liveFeatures, liveFrame, mirror, relinkCameras } from './perform';

declare global {
  interface Window {
    moshpit: MoshpitApi;
  }
}

export const MAX_EXPORT = 8192;
/** Long side image media are decoded at for working renders (the prototype's cap). */
const WORK_CAP = 2048;
const VARIATION_SIZE = 400;

export const pool = new RenderPool(store.getState().workers || undefined);
attachPool(pool);

export const setStatus = (text: string, kind: StatusKind = '') => store.setState({ status: { text, kind } });
export const errMsg = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const randomSeed = () => Math.floor(Math.random() * 999999);

/**
 * Run a command, reporting a rejection in the status bar instead of throwing. An edit to a frozen track asks
 * whether to unfreeze it (Ableton's); on yes the track thaws and the edit goes through.
 */
export function tryRun<T = unknown>(name: string, args: Record<string, unknown>, key: string | null = null): T | undefined {
  try {
    return actions.run<T>(name, args, key);
  } catch (e) {
    const frozen = frozenTrackOf(store.getState().project, name, args);
    if (frozen && window.confirm(`${frozen.name} is frozen: its rendered video plays instead of its clips. Unfreeze it and make the edit?`)) {
      actions.run('track.freeze', { track: frozen.id }, key);
      return tryRun(name, args, key);
    }
    setStatus(errMsg(e), 'err');
    return undefined;
  }
}

export const compSize = (p: Project, comp: Comp, longSide = comp.longSide) => engineCompSize(p, comp, longSide);

// ---------- render requests ----------

/** Supplies a video frame's pixels. */
export type VideoGetter = (n: VideoNeed) => Promise<Uint8Array>;

/** One-off decodes: previews may use the proxy, finals never do. */
export const previewFrames: VideoGetter = (n) => decodeNeed(n, proxyOk(n));
export const finalFrames: VideoGetter = (n) => decodeNeed(n, false);

/** Everything a worker needs to render `compId` at `frame`: the timeline, image hashes and decoded video frames. */
export async function buildRequest(
  p: Project, compId: string, frame: number, longSide: number, png: boolean, getVideo: VideoGetter, historyCap?: number,
): Promise<RenderRequest> {
  const needs = framesNeeded(p, compId, frame, longSide, historyCap);
  const videos: Record<string, RawFrame> = {};
  await Promise.all(
    needs.map(async (n) => {
      // A live camera gives its current frame (black while it isn't open).
      const d = n.media.origin === 'live' ? (liveFrame(n) ?? new Uint8Array(n.width * n.height * 4)) : await getVideo(n);
      videos[n.key] = { width: n.width, height: n.height, data: d.slice().buffer };
    }),
  );
  // Pictures the workers must hold bytes for (generators are drawn from their settings instead).
  const images = p.media.filter((m) => !m.video && !m.audio && !m.generator && isAvailable(m)).map((m) => m.hash);
  // Audio analyses, when any comp has automation or musical seeds that read them.
  const analyses = p.comps.some((c) => c.automation.length || c.audio.length)
    ? p.media.filter((m) => (m.audio || m.video?.hasAudio) && audioData(m.hash)).map((m) => m.hash)
    : [];
  for (const h of analyses) if (!pool.hasAnalysis(h)) pool.addAnalysis(h, audioData(h)!.analysis);
  return {
    timeline: { media: p.media, comps: p.comps, tempo: p.tempo, markers: p.markers, patterns: p.patterns },
    analyses,
    comp: compId, frame, longSide, sourceCap: Math.max(WORK_CAP, longSide), images, videos, flatten: true, png,
    live: liveFeatures(),
    shareHistory: historyDepth(p.comps.find((c) => c.id === compId)!) > 0,
  };
}

export const render = async (p: Project, compId: string, frame: number, longSide: number, lane: Lane, png = false, getVideo = previewFrames) =>
  pool.render(await buildRequest(p, compId, frame, longSide, png, getVideo), lane);

/** Sources the comp graph needs that aren't linked this session. */
function missingMedia(p: Project) {
  return p.media.filter((m) => !isAvailable(m));
}

// ---------- monitor ----------

let monitor: HTMLCanvasElement | null = null;
let last: RenderOutput | null = null;
export function attachMonitor(c: HTMLCanvasElement | null) {
  monitor = c;
  if (c && last) draw(last);
}

/** Draw a frame on the monitor. `scale` > 1: a sharper render, shown at the size the normal preview would be. */
export function draw(o: RenderOutput, scale = 1) {
  last = o;
  if (!monitor) return;
  monitor.width = o.width;
  monitor.height = o.height;
  monitor.style.width = scale !== 1 ? `${o.width / scale}px` : '';
  monitor.style.height = scale !== 1 ? `${o.height / scale}px` : '';
  const img = new ImageData(new Uint8ClampedArray(o.data), o.width, o.height);
  monitor.getContext('2d')!.putImageData(img, 0, 0);
  mirror(img);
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

/** How far back a comp's temporal effects read, at most (0: none). Playback and exports size their buffers by it. */
export const historyDepth = (c: Comp) =>
  Math.max(
    c.finalGraph ? graphHistory(c.finalGraph, historyNeeded) : historyNeeded(c.finalChain),
    ...c.tracks.flatMap((t) => t.clips.map((k) => (k.graph ? graphHistory(k.graph, historyNeeded) : historyNeeded(k.chain)) + historyNeeded(t.chain ?? []))),
  );

/** Whether a comp has an effect that carries on from its own last output (Feedback, Datamosh bleed): then its frames render in order on one worker. */
export const compCarries = (c: Comp) => carriesState(c.finalChain) || c.tracks.some((t) => carriesState(t.chain ?? []) || t.clips.some((k) => carriesState(k.chain)));

/** Preview long side: video-length comps preview at the preview size (a cap, so the export size never slows playback); stills at full size. */
export const previewLong = (comp: Comp) => {
  const cap = store.getState().preview;
  return comp.frames > 1 && cap > 0 ? Math.min(comp.longSide, cap) : comp.longSide;
};

/** Previews run one at a time: decodes start ffmpeg, so overlapping them during a scrub would pile up processes. */
let previewBusy = false;
let previewAgain = false;

async function renderPreview() {
  if (previewBusy) {
    previewAgain = true;
    return;
  }
  previewBusy = true;
  try {
    await renderPreviewOnce();
  } finally {
    previewBusy = false;
    if (previewAgain) {
      previewAgain = false;
      void renderPreview();
    }
  }
}

async function renderPreviewOnce() {
  const s = store.getState();
  if (s.playing) return;
  const comp = currentComp(s), p = s.project;
  const missing = missingMedia(p);
  if (missing.length) {
    setStatus(`Missing media: ${missing.map((m) => m.name).join(', ')}. Relink it in Sources.`, 'err');
    return;
  }
  const mine = ++generation, full = previewLong(comp);
  // Zoomed in past 100%: render sharper (up to the comp's full size) and show it at the same size on screen.
  const sharp = s.view.z > 1 && !drafting ? Math.min(comp.longSide, Math.round(full * s.view.z)) : full;
  const long = drafting ? Math.max(256, Math.round(full / 2)) : sharp;
  setStatus('Rendering…', 'busy');
  try {
    const o = await render(p, comp.id, s.frame, long, 'preview');
    if (mine !== generation) return;
    draw(o, long / full);
    store.setState({
      notes: o.notes,
      times: o.times ?? {},
      dims: `${o.width}×${o.height}px · seed ${comp.seed}${long !== comp.longSide ? ` · preview 1/${Math.round(comp.longSide / long)}` : ''}`,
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
  const px = monitor.getContext('2d')!.getImageData(x, y, 1, 1).data;
  return '#' + [px[0], px[1], px[2]].map((v) => v.toString(16).padStart(2, '0')).join('');
}

// ---------- seed, variations, resample ----------

export function reseed() {
  tryRun('comp.set', { comp: currentComp(store.getState()).id, seed: randomSeed() });
}

/**
 * Render one variation tile of the current comp and frame at a given seed: a take of the target clip (its own
 * seed), or, with no clip to take, the comp's seed.
 */
export function renderVariation(seed: number) {
  const s = store.getState(), comp = currentComp(s), clip = targetClip();
  const withSeed = (c: Comp): Comp =>
    clip ? { ...c, tracks: c.tracks.map((t) => ({ ...t, clips: t.clips.map((k) => (k.id === clip ? { ...k, seed } : k)) })) } : { ...c, seed };
  const p = { ...s.project, comps: s.project.comps.map((c) => (c.id === comp.id ? withSeed(c) : c)) };
  return render(p, comp.id, s.frame, Math.min(VARIATION_SIZE, comp.longSide), 'batch');
}

/** Shift+R: the target clip's next take (its previous with a negative step). Without takes, the comp reseeds. */
export function nextTake(step = 1) {
  const s = store.getState(), id = targetClip();
  const clip = id ? locateClip(s.project, id).clip : null;
  if (!clip?.takes?.length) return reseed();
  const seed = tryRun<number>('clip.take', { clip: clip.id, step });
  if (seed !== undefined) setStatus(`Take ${clip.takes.indexOf(seed) + 1} of ${clip.takes.length} (seed ${seed})`);
}

/** The clip resample and source edits apply to: the selected clip, else the top clip under the playhead. */
export function targetClip(): string | null {
  const s = store.getState(), sel = currentClip(s);
  if (sel) return sel.id;
  for (const { track: t } of visibleTracks(s)) {
    const c = t.clips.find((k) => s.frame >= k.start && s.frame < k.start + k.length);
    if (c) return c.id;
  }
  return null;
}

/** Resample the current frame into a still media item. */
export async function resample() {
  const s = store.getState(), comp = currentComp(s), clip = targetClip();
  if (!clip) return setStatus('Select a clip to resample into.', 'err');
  setStatus('Resampling…', 'busy');
  try {
    const o = await render(s.project, comp.id, s.frame, comp.longSide, 'batch', true, finalFrames);
    const ref = await registerMedia(new Uint8Array(o.data), `resample-${comp.seed}`, 'resample');
    const mode = store.getState().resampleMode, key = `resample:${ref.id}`;
    actions.run('media.add', { item: ref }, key);
    actions.run('resample.apply', { clip, media: ref.id, mode }, key);
    actions.endGesture();
    setStatus(mode === 'add' ? 'Added the render as a source' : mode === 'first' ? 'The render replaced source 1' : 'The render is now the only source');
  } catch (e) {
    setStatus('Resample failed: ' + errMsg(e), 'err');
  }
}

// ---------- sources ----------

type Incoming = PickedFile | { kind: 'image'; name: string; bytes: Uint8Array; path?: string };

/**
 * Add files as media and as sources of the target clip (or a new clip on the top track at the playhead).
 * All of it is one undo step. Generated samples give way to the first real media, as in the prototype.
 */
/**
 * Where imported media goes. 'auto': into the bin, except on a fresh project (one empty mosh clip, or one still
 * showing the sample pictures), where the first real media fills that clip, as in the prototype.
 */
export type AddTarget =
  | { to: 'auto' }
  | { to: 'bin' }
  | { to: 'track'; track: string; start: number; insert: boolean }
  | { to: 'clip'; clip: string }
  | { to: 'audio'; track: string; start: number };

/** The one mosh clip of a fresh project (empty, or holding only the sample pictures), if the project is still in that state. */
function sampleClip(p: Project): string | null {
  if (p.media.some((m) => m.origin !== 'sample')) return null;
  const clips = p.comps.flatMap((c) => c.tracks.flatMap((t) => t.clips));
  return clips.length === 1 && clips[0].kind === 'mosh' && clips[0].sources.every((s) => 'media' in s) ? clips[0].id : null;
}

/**
 * Put the prototype's sample pictures into a fresh project's clip (the walkthrough's "no pictures handy" step,
 * and the e2e tests). Nothing happens once the project has real media.
 */
export async function placeSamples() {
  const clip = sampleClip(store.getState().project);
  if (!clip) return false;
  const refs = await makeSamples();
  const key = `samples:${refs[0].id}`;
  for (const r of refs) actions.run('media.add', { item: r }, key);
  for (const r of refs) actions.run('source.add', { clip, source: { media: r.id } }, key);
  actions.endGesture();
  store.setState({ clipId: clip, selected: [clip], tab: 'clip' });
  return true;
}
(globalThis as unknown as { __moshpitSamples?: () => Promise<boolean> }).__moshpitSamples = () => ready.then(placeSamples);

/** A new generator (solid, gradient, text) at the comp's size: into the bin, and onto the timeline at the playhead. */
export function addGenerator(type: string) {
  const s = store.getState(), comp = currentComp(s), def = GENERATORS[type];
  if (!def) return;
  const [width, height] = engineCompSize(s.project, comp);
  const generator = { type, params: defaults(def.params) as Record<string, unknown> };
  const n = s.project.media.filter((m) => m.generator?.type === type).length;
  const item: MediaItem = { id: newMediaId(), name: `${def.label}${n ? ` ${n + 1}` : ''}`, hash: generatorHash(generator, width, height), width, height, origin: 'generator', generator };
  const key = `gen:${item.id}`;
  actions.run('media.add', { item }, key);
  const fresh = sampleClip(s.project);
  if (fresh) {
    // A fresh project: the generator fills the empty clip, as a first import would.
    actions.run('source.add', { clip: fresh, source: { media: item.id } }, key);
    actions.endGesture();
    store.setState({ clipId: fresh, selected: [fresh], tab: 'clip' });
  } else {
    const track = (s.trackId && comp.tracks.find((t) => t.id === s.trackId)?.id) ?? comp.tracks[0].id;
    placeMedia([{ media: item.id }], track, s.frame, false, key);
    actions.endGesture();
  }
  setStatus(`Added ${def.label.toLowerCase()}: edit it on the Clip tab`);
}

/** Import files as media, then place them per `target`. All of it is one undo step. */
export async function addFiles(files: Incoming[], target: AddTarget = { to: 'auto' }) {
  if (!files.length) return;
  const { refs, failed } = await filesToMedia(files);
  if (refs.length) {
    const key = `add:${refs[0].id}`;
    try {
      // Only pictures replace the samples; audio files always go to the bin.
      const samples = target.to === 'auto' && refs.every((r) => !r.audio) ? sampleClip(store.getState().project) : null;
      for (const r of refs) actions.run('media.add', { item: r }, key);
      if (samples) {
        // Replace the generated samples in the sample clip, then drop them from the bin.
        const s = store.getState();
        const n = locateClip(s.project, samples).clip.sources.length;
        for (let i = n - 1; i >= 0; i--) actions.run('source.remove', { clip: samples, index: i }, key);
        for (const r of refs) actions.run('source.add', { clip: samples, source: { media: r.id } }, key);
        for (const m of store.getState().project.media.filter((x) => x.origin === 'sample')) actions.run('media.remove', { media: m.id }, key);
        // The first video with sound plays its sound under the clip.
        const voiced = refs.find((r) => r.video?.hasAudio);
        if (voiced) {
          const c = locateClip(store.getState().project, samples).clip;
          placeSound(voiced.id, c.id, c.start, c.length, key);
        }
        store.setState({ clipId: samples, selected: [samples] });
      } else if (target.to === 'track') {
        const pics = refs.filter((r) => !r.audio);
        if (pics.length) placeMedia(pics.map((r) => ({ media: r.id })), target.track, target.start, target.insert, key);
        if (pics.length < refs.length) setStatus('Audio files go on audio tracks: drop them on one (or add one with + Audio).', 'err');
      } else if (target.to === 'audio') {
        placeAudio(refs.map((r) => r.id), target.track, target.start, key);
      } else if (target.to === 'clip') {
        for (const r of refs) actions.run('source.add', { clip: target.clip, source: { media: r.id } }, key);
      } else {
        store.setState({ tab: 'bin' });
        setStatus(`Added ${refs.length} item${refs.length === 1 ? '' : 's'} to the bin. Drag them onto the timeline.`);
      }
      actions.endGesture();
    } catch (e) {
      setStatus(errMsg(e), 'err');
    }
    for (const r of refs) {
      if (r.video) prepareVideo(r);
      void prepareAudio(r);
    }
  }
  if (failed.length) setStatus(`Could not read ${failed.join(', ')}. Try exporting it as JPG, PNG or MP4.`, 'err');
}

/** Put media's sound on an audio track, one after another from `start`. Selects the last one. */
export function placeAudio(mediaIds: string[], track: string, start: number, key: string | null = null) {
  const k = key ?? `audio:${Date.now()}`;
  let at = start, last: string | null = null;
  try {
    for (const media of mediaIds) {
      last = actions.run<string>('audio.addClip', { track, start: at, media }, k);
      const c = store.getState().project.comps.flatMap((x) => x.audio.flatMap((t) => t.clips)).find((x) => x.id === last)!;
      at = c.start + c.length;
    }
  } catch (e) {
    setStatus(errMsg(e), 'err');
  }
  if (!key) actions.endGesture();
  if (last) store.setState({ audioClipId: last });
}

/** Drop sources onto a track as media clips, one after another from `start`. Selects the last one. */
export function placeMedia(sources: ({ media: string } | { comp: string })[], track: string, start: number, insert: boolean, key: string | null = null) {
  const k = key ?? `place:${Date.now()}`;
  let at = start, last: string | null = null;
  try {
    for (const source of sources) {
      last = actions.run<string>('clip.addMedia', { track, start: at, source, insert }, k);
      const c = locateClip(store.getState().project, last).clip;
      if ('media' in source) placeSound(source.media, c.id, c.start, c.length, k);
      at = c.start + c.length;
    }
  } catch (e) {
    setStatus(errMsg(e), 'err');
  }
  if (!key) actions.endGesture();
  if (last) store.setState({ clipId: last, selected: [last], trackId: track, tab: 'clip' });
}

/** A video with sound brings its sound along: onto the first audio track free over its span (a new one if none is), linked to its picture. */
function placeSound(media: string, picture: string, start: number, length: number, key: string) {
  const s = store.getState(), m = s.project.media.find((x) => x.id === media);
  if (!m?.video?.hasAudio) return;
  const comp = currentComp(s), end = start + length;
  const free = comp.audio.find((t) => t.clips.every((c) => c.start + c.length <= start || c.start >= end));
  try {
    const track = free?.id ?? actions.run<string>('audio.addTrack', { comp: comp.id }, key);
    const audio = actions.run<string>('audio.addClip', { track, start, media, length }, key);
    actions.run('clip.link', { clip: picture, audio }, key);
    void prepareAudio(m);
  } catch (e) {
    setStatus(`The picture is placed but its sound isn't: ${errMsg(e)}`, 'err');
  }
}

/** Add a bin item (media or comp) as a source of a clip; a plain media clip becomes a mosh clip to take it. */
export function addSourceToClip(clip: string, source: { media: string } | { comp: string }) {
  const key = `addsrc:${Date.now()}`;
  try {
    const c = locateClip(store.getState().project, clip).clip;
    if (c.kind !== 'mosh') actions.run('clip.convert', { clip }, key);
    actions.run('source.add', { clip, source }, key);
    actions.endGesture();
    store.setState({ tab: 'clip', clipId: clip, selected: [clip] });
    setStatus('Added as a source of the selected clip');
  } catch (e) {
    setStatus(errMsg(e), 'err');
  }
}

/** Add the composite of the tracks below as a source of a mosh clip. */
export function addBelowSource(clip: string) {
  tryRun('source.add', { clip, source: { below: true } });
}

/** Add an existing comp as a source of the target clip. */
export function addCompSource(compId: string) {
  const clip = targetClip();
  if (!clip) return setStatus('Select a clip first.', 'err');
  tryRun('source.add', { clip, source: { comp: compId } });
}

/** Filmstrip and proxy for a video, made in the background. */
export function prepareVideo(ref: MediaItem) {
  if (!ref.video || !ref.path) return;
  const { hash } = ref;
  if (!store.getState().strips[hash])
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

export async function addImagesDialog(target: AddTarget = { to: 'auto' }) {
  await addFiles(await window.moshpit.openMedia(true), target);
}

/** Files dropped or pasted into the window. Dropped files have paths; pasted image data is stored like a resample. */
export async function addBrowserFiles(list: FileList | File[], target: AddTarget = { to: 'auto' }) {
  const all = [...list].map((f) => ({ f, path: window.moshpit.pathForFile(f) }));
  const onDisk = all.filter((x) => x.path).map((x) => x.path);
  const pasted = all.filter((x) => !x.path && x.f.type.startsWith('image/')).map((x) => x.f);
  if (!onDisk.length && !pasted.length) return setStatus('Those files are not images or videos.', 'err');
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
  await addFiles([...picked, ...fromPaste], target);
}

export async function relink(media: MediaItem) {
  const [f] = await window.moshpit.openMedia(false);
  if (!f) return;
  try {
    const nr = f.kind === 'video' ? registerVideo(f) : f.kind === 'audio' ? registerAudio(f) : await registerMedia(f.bytes, f.name, 'file', f.path);
    tryRun('media.relink', { media: media.id, item: { ...nr, id: media.id } });
    prepareVideo(nr);
    void prepareAudio(nr);
  } catch (e) {
    setStatus(`Could not read ${f.name}: ${errMsg(e)}`, 'err');
  }
}

// ---------- export (single frame) ----------

export async function exportPng() {
  const s = store.getState(), comp = currentComp(s), long = Math.min(MAX_EXPORT, s.exportSize || comp.longSide);
  setStatus(`Rendering ${long}px for export…`, 'busy');
  try {
    const o = await render(s.project, comp.id, s.frame, long, 'batch', true, finalFrames);
    const path = await window.moshpit.savePng(`moshpit-${comp.seed}.png`, new Uint8Array(o.data));
    setStatus(path ? `Exported ${o.width}×${o.height} to ${basename(path)}` : 'Export cancelled');
  } catch (e) {
    setStatus('Export failed: ' + errMsg(e), 'err');
  }
}

// ---------- presets ----------

/** A v1 preset from the selected clip's base and chain plus its comp's settings. */
export async function exportPreset() {
  const s = store.getState(), comp = currentComp(s), clip = currentClip(s);
  if (!clip) return setStatus('Select a clip to save its preset.', 'err');
  if (clip.graph) return setStatus('Presets hold a base mix and one chain: turn the graph back into a stack to save one.', 'err');
  const still: Still = { version: 1, seed: comp.seed, longSide: comp.longSide, aspect: comp.aspect, background: comp.background, clip: { base: clip.base, chain: clip.chain } };
  const path = await window.moshpit.savePreset(`moshpit-preset-${comp.seed}.json`, JSON.stringify(exportPresetV1(still), null, 2));
  if (path) setStatus('Saved preset ' + basename(path));
}

export async function importPreset() {
  const clip = targetClip();
  if (!clip) return setStatus('Select a clip to load a preset into.', 'err');
  const f = await window.moshpit.openPreset();
  if (!f) return;
  try {
    actions.run('preset.import', { clip, preset: JSON.parse(f.text) });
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
  const dir = dirname(path), mediaDir = MEDIA_DIR(path), embedded: EmbeddedMedia[] = [];
  // Samples and resamples have no file of their own (or live in the app's cache): write them next to the project.
  const media = s.project.media.map((m) => {
    if (m.origin === 'file' && m.path) return m;
    // Live inputs have no file: they reopen by name. Generators are drawn from their settings.
    if (m.origin === 'live' || m.generator) return m;
    if (m.path && m.path.replace(/\\/g, '/').includes(`/${mediaDir}/`)) return m;
    if (m.video && m.path) {
      const rel = `${mediaDir}/${basename(m.path)}`;
      embedded.push({ rel, from: m.path });
      return { ...m, path: resolve(dir, rel) };
    }
    const rel = `${mediaDir}/${m.hash.slice(0, 16)}.png`, bytes = mediaBytes(m.hash);
    if (bytes) embedded.push({ rel, bytes });
    return { ...m, path: resolve(dir, rel) };
  });
  const project = { ...s.project, media };
  try {
    await window.moshpit.writeProject(path, JSON.stringify(toFile(project, (abs) => relative(dir, abs)), null, 2), embedded);
    store.setState({ project, saved: project, projectPath: path });
    autosaved = project;
    void window.moshpit.autosaveClear(autosaveKey(s));
    void window.moshpit.autosaveClear('untitled');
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

export async function newProjectCmd() {
  if (!(await confirmDiscard())) return;
  actions.load(newProject(), null);
  setStatus('New project: drop pictures, video or audio anywhere, or make a solid, gradient or text in the bin');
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

/**
 * Open a project's text: link its media (images decoded, videos probed, audio prepared) and load it. Returns the
 * names of media that couldn't be found and a promise for the audio preparation (analysis) to finish.
 */
export async function loadProject(path: string, text: string): Promise<{ missing: string[]; audio: Promise<unknown> } | undefined> {
  const dir = dirname(path);
  let p: Project;
  try {
    p = fromFile(text, (rel) => resolve(dir, rel));
  } catch (e) {
    setStatus(errMsg(e), 'err');
    return undefined;
  }
  const missing: string[] = [], audio: Promise<unknown>[] = [];
  for (const m of p.media) {
    if (isAvailable(m) || m.origin === 'live') continue;
    if (m.video || m.audio) {
      let f: PickedFile | undefined;
      try {
        [f] = m.path ? await window.moshpit.readMedia([m.path]) : [];
      } catch {
        f = undefined;
      }
      if (f?.kind === 'video') {
        registerVideo(f);
        prepareVideo(m);
        audio.push(prepareAudio(m) ?? Promise.resolve());
      } else if (f?.kind === 'audio') {
        registerAudio(f);
        audio.push(prepareAudio(m) ?? Promise.resolve());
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
  missing.push(...(await relinkCameras(p.media)));
  actions.load(p, path);
  setStatus(missing.length ? `Missing media: ${missing.join(', ')}. Relink it in Sources.` : 'Opened ' + basename(path), missing.length ? 'err' : '');
  return { missing, audio: Promise.allSettled(audio) };
}

// ---------- dev: keep the project across hot reloads ----------

// ---------- autosave ----------

const AUTOSAVE_MS = 30_000;
const autosaveKey = (s: AppState) => s.projectPath ?? 'untitled';
let autosaved: Project | null = null;

/** Write a snapshot of unsaved work (absolute media paths, as the dev session does): the project, where you were, when. */
export async function autosave(force = false) {
  const s = store.getState();
  if (!force && (!isDirty(s) || s.project === autosaved)) return false;
  if (!isDirty(s)) return false;
  autosaved = s.project;
  const snap = { text: JSON.stringify(toFile(s.project, (abs) => abs)), path: s.projectPath, time: Date.now(), compId: s.compId, frame: s.frame };
  await window.moshpit.autosaveWrite(autosaveKey(s), JSON.stringify(snap));
  return true;
}

/** At launch: offer each snapshot left by a session that didn't save (newest first); what isn't wanted is dropped. */
async function recoverAutosaves() {
  if (window.moshpit.quiet && !window.moshpit.recover) return false;
  const list = (await window.moshpit.autosaveList().catch(() => [])).map((f) => ({ file: f.file, snap: JSON.parse(f.text) as { text: string; path: string | null; time: number; compId: string; frame: number } }));
  list.sort((a, b) => b.snap.time - a.snap.time);
  let recovered = false;
  for (const { snap } of list) {
    const name = snap.path ? basename(snap.path) : 'an untitled project', when = new Date(snap.time).toLocaleString();
    if (!recovered && window.confirm(`Moshpit closed with unsaved changes to ${name} (${when}). Recover them?`)) {
      const r = await loadProject(snap.path ?? 'recovered.mosh', snap.text);
      if (r) {
        const p = store.getState().project;
        store.setState({ projectPath: snap.path, saved: { ...p }, compId: p.comps.some((c) => c.id === snap.compId) ? snap.compId : p.mainComp, frame: snap.frame });
        setStatus(`Recovered unsaved work from ${when}: save it to keep it`);
        recovered = true;
      }
    }
  }
  await window.moshpit.autosaveClear(null);
  autosaved = store.getState().project;
  return recovered;
}
(globalThis as unknown as { __moshpitAutosave?: () => Promise<boolean> }).__moshpitAutosave = () => autosave(true);

const DEV_KEY = 'moshpit.dev.session';

/** `pnpm dev` only: before a reload, keep the project (and where you were) in session storage. */
if (import.meta.env.DEV)
  window.addEventListener('beforeunload', () => {
    const s = store.getState();
    try {
      sessionStorage.setItem(DEV_KEY, JSON.stringify({ text: JSON.stringify(toFile(s.project, (abs) => abs)), path: s.projectPath, clean: !isDirty(s), frame: s.frame, compId: s.compId }));
    } catch {
      /* too big for session storage: start fresh */
    }
  });

/** After a dev reload, bring the project back (samples regenerate with the same hashes, so they relink). */
async function restoreDevSession() {
  if (!import.meta.env.DEV) return false;
  let saved: { text: string; path: string | null; clean: boolean; frame: number; compId: string } | null = null;
  try {
    saved = JSON.parse(sessionStorage.getItem(DEV_KEY) ?? 'null');
    sessionStorage.removeItem(DEV_KEY);
  } catch {
    return false;
  }
  if (!saved) return false;
  const r = await loadProject(saved.path ?? 'dev-session.mosh', saved.text);
  if (!r) return false;
  const p = store.getState().project;
  store.setState({ projectPath: saved.path, saved: saved.clean ? p : { ...p }, compId: p.comps.some((c) => c.id === saved!.compId) ? saved.compId : p.mainComp, frame: saved.frame });
  setStatus('Restored the project after a reload (dev)');
  return true;
}

// ---------- boot ----------

let booted = false;
/** Resolves once boot has settled on a project (tests wait on it before editing). */
let bootDone!: () => void;
export const ready = new Promise<void>((r) => (bootDone = r));
export async function boot() {
  if (booted) return;
  booted = true;
  try {
    await bootInner();
  } finally {
    bootDone();
  }
}

async function bootInner() {
  store.subscribe((s, prev) => {
    if (s.project !== prev.project || s.compId !== prev.compId) scheduleRender(drafting ? 0 : 60);
    // Zooming the monitor in (or back to fit) re-renders at the matching sharpness.
    else if (s.view.z !== prev.view.z && (s.view.z > 1 || prev.view.z > 1)) scheduleRender(200);
    if (s.project !== prev.project || s.saved !== prev.saved || s.projectPath !== prev.projectPath) syncTitle();
  });
  syncTitle();
  window.moshpit.onProxyProgress((hash, f) => store.setState((st) => ({ proxyProgress: { ...st.proxyProgress, [hash]: f } })));
  // A project opened at launch may already be here.
  const s = store.getState();
  if (s.projectPath || s.project.media.length) return;
  window.setInterval(() => void autosave(), AUTOSAVE_MS);
  if (await recoverAutosaves()) return;
  if (await restoreDevSession()) return;
  actions.load(newProject(), null);
  setStatus('Drop pictures, video or audio anywhere to start, or make a solid, gradient or text in the bin');

  const clip = store.getState().clipId;
  const chain = clip ? locateClip(store.getState().project, clip).clip.chain : [];
  store.setState({ open: Object.fromEntries(chain.slice(1, 2).map((f) => [f.id, true])) });
}

function syncTitle() {
  const s = store.getState(), dirty = isDirty(s);
  window.moshpit.setTitle(`${s.projectPath ? basename(s.projectPath) : 'Untitled'}${dirty ? ' •' : ''} — Moshpit`, dirty);
}

