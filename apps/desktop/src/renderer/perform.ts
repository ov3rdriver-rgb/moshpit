// Performance mode: the fullscreen output window (mirrors the monitor), live cameras and capture cards as media,
// and a live audio input (mic or interface) analysed in real time for the 'live' audio track and onset triggers.
import { LIVE_TRACK, type LiveFeatures, type MediaItem, type VideoNeed } from '@moshpit/engine';
import { setStatus, tryRun } from './controller';
import { newMediaId, setLinked } from './media';
import { actions, currentComp, store } from './store';

// ---------- output window ----------

let output: Window | null = null, outputCanvas: HTMLCanvasElement | null = null, lastImage: ImageData | null = null;

/** Open the output window (on the display chosen in main), or bring it back. Esc in it closes it. */
export async function openOutput(display: number | null) {
  await window.moshpit.setOutputDisplay(display);
  if (output && !output.closed) output.close();
  const w = window.open('', 'moshpit-output', 'popup');
  if (!w) return setStatus('The output window could not open.', 'err');
  output = w;
  w.document.title = 'Moshpit output';
  w.document.body.style.cssText = 'margin:0;background:#000;overflow:hidden;cursor:none;display:flex;align-items:center;justify-content:center;height:100vh';
  outputCanvas = w.document.createElement('canvas');
  outputCanvas.width = outputCanvas.height = 0;
  outputCanvas.style.cssText = 'max-width:100vw;max-height:100vh;width:100vw;height:100vh;object-fit:contain;image-rendering:auto';
  w.document.body.appendChild(outputCanvas);
  // Show what the monitor shows now, without waiting for the next render.
  if (lastImage) mirror(lastImage);
  w.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeOutput();
  });
  w.addEventListener('beforeunload', () => {
    output = null;
    outputCanvas = null;
    store.setState({ performing: false });
  });
  store.setState({ performing: true });
  setStatus('Output open (Esc in it, or Close output, to close). Keys 1–6 load recipes onto the selected clip.');
}

export function closeOutput() {
  output?.close();
  output = null;
  outputCanvas = null;
  store.setState({ performing: false });
}

/** Draw a rendered frame to the output window and the Spout window too (called with every monitor draw). */
export function mirror(img: ImageData) {
  lastImage = img;
  if (outputCanvas) {
    if (outputCanvas.width !== img.width || outputCanvas.height !== img.height) {
      outputCanvas.width = img.width;
      outputCanvas.height = img.height;
    }
    outputCanvas.getContext('2d')!.putImageData(img, 0, 0);
  }
  if (spoutPort) {
    // The Spout window matches the frame's size, so receivers get it pixel for pixel.
    const size = `${img.width}x${img.height}`;
    if (size !== spoutSize) {
      spoutSize = size;
      void window.moshpit.spoutResize(img.width, img.height);
    }
    const buf = img.data.slice().buffer;
    spoutPort.postMessage({ w: img.width, h: img.height, buf }, [buf]);
  }
}

// ---------- Spout / Syphon ----------

/** The frame channel to the hidden Spout window (main/spout.ts), and the size it was last given. */
let spoutPort: MessagePort | null = null, spoutSize = '';
window.addEventListener('message', (e) => {
  if (e.data === 'moshpit-spout-port' && e.ports[0]) {
    spoutPort = e.ports[0];
    if (lastImage) mirror(lastImage);
  }
});

/** Send the picture to Spout (Windows) or Syphon (macOS) as "Moshpit". */
export async function startSpout() {
  const st = await window.moshpit.spoutStatus();
  if (!st.available) return setStatus('Spout/Syphon output isn\u2019t available on this system.', 'err');
  try {
    spoutSize = lastImage ? `${lastImage.width}x${lastImage.height}` : '';
    await window.moshpit.spoutStart(lastImage?.width ?? 1280, lastImage?.height ?? 720);
    store.setState({ spouting: true });
    setStatus('Sending to Spout/Syphon as "Moshpit"');
  } catch (e) {
    setStatus(`Spout failed: ${e instanceof Error ? e.message : e}`, 'err');
  }
}

export function stopSpout() {
  spoutPort?.close();
  spoutPort = null;
  void window.moshpit.spoutStop();
  store.setState({ spouting: false });
}

// ---------- live cameras ----------

/** Open cameras by media hash: the playing <video> each frame is grabbed from. */
const cams = new Map<string, HTMLVideoElement>();

export async function cameras(): Promise<MediaDeviceInfo[]> {
  return (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === 'videoinput');
}

async function openCamera(label: string, deviceId?: string): Promise<HTMLVideoElement> {
  const id = deviceId ?? (await cameras()).find((d) => d.label === label)?.deviceId;
  const stream = await navigator.mediaDevices.getUserMedia({ video: { ...(id ? { deviceId: { exact: id } } : {}), width: { ideal: 1920 }, height: { ideal: 1080 } }, audio: false });
  const v = document.createElement('video');
  v.muted = true;
  v.playsInline = true;
  v.srcObject = stream;
  await v.play();
  if (!v.videoWidth) await new Promise((r) => v.addEventListener('loadedmetadata', r, { once: true }));
  return v;
}

/** Add a camera or capture card to the bin as live media (place it like any video clip). */
export async function addCamera(device: MediaDeviceInfo) {
  try {
    const v = await openCamera(device.label, device.deviceId);
    const label = device.label || 'Camera';
    const hash = `live:${label}`;
    cams.set(hash, v);
    setLinked(hash, true);
    // A video that never ends: each frame reads the camera as it is now.
    const item: MediaItem = {
      id: newMediaId(), name: label, hash, width: v.videoWidth, height: v.videoHeight, origin: 'live',
      video: { fps: 30, duration: 86400, frames: 30 * 86400, hasAudio: false }, live: { kind: 'camera', label },
    };
    tryRun('media.add', { item });
    setStatus(`Added ${label}: drag it from the bin onto a track`);
    return item.id;
  } catch (e) {
    setStatus(`Camera failed: ${e instanceof Error ? e.message : e}`, 'err');
    return undefined;
  }
}

/** Reopen a project's cameras by their labels (when it loads). Returns the ones not found. */
export async function relinkCameras(media: MediaItem[]): Promise<string[]> {
  const missing: string[] = [];
  for (const m of media.filter((x) => x.origin === 'live' && x.live)) {
    if (cams.has(m.hash)) continue;
    try {
      cams.set(m.hash, await openCamera(m.live!.label));
      setLinked(m.hash, true);
    } catch {
      missing.push(m.name);
    }
  }
  return missing;
}

const grab = document.createElement('canvas');
/** The camera's current frame, cover-fitted to what the render needs. */
export function liveFrame(n: VideoNeed): Uint8Array | null {
  const v = cams.get(n.media.hash);
  if (!v || !v.videoWidth) return null;
  grab.width = n.width;
  grab.height = n.height;
  const x = grab.getContext('2d', { willReadFrequently: true })!, sc = Math.max(n.width / v.videoWidth, n.height / v.videoHeight);
  const w = v.videoWidth * sc, h = v.videoHeight * sc;
  x.drawImage(v, (n.width - w) / 2, (n.height - h) / 2, w, h);
  return new Uint8Array(x.getImageData(0, 0, n.width, n.height).data.buffer);
}

// ---------- live audio input ----------

let audio: { ctx: AudioContext; stream: MediaStream; timer: ReturnType<typeof setInterval> } | null = null;
const live: LiveFeatures = { level: 0, flux: 0, bands: new Array(8).fill(0), onset: 0, onsets: 0 };
/** Listeners for live onsets (onset triggers on the live track). */
const onsetHandlers = new Set<() => void>();
export const onLiveOnset = (fn: () => void) => (onsetHandlers.add(fn), () => onsetHandlers.delete(fn));

/** The live input's features now (undefined when no input is running). */
export const liveFeatures = (): LiveFeatures | undefined => (audio ? { ...live, bands: [...live.bands] } : undefined);

export async function audioInputs(): Promise<MediaDeviceInfo[]> {
  return (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === 'audioinput');
}

/**
 * Start analysing an audio input: level (RMS), 8 log bands, spectral flux and onsets (flux over an adaptive
 * threshold), each normalised against a slowly falling peak so quiet and loud inputs both use the full range.
 */
export async function startAudioInput(deviceId?: string) {
  stopAudioInput();
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { ...(deviceId ? { deviceId: { exact: deviceId } } : {}), echoCancellation: false, noiseSuppression: false, autoGainControl: false },
    video: false,
  });
  const ctx = new AudioContext(), an = ctx.createAnalyser();
  an.fftSize = 2048;
  an.smoothingTimeConstant = 0;
  ctx.createMediaStreamSource(stream).connect(an);
  const time = new Float32Array(an.fftSize), freq = new Float32Array(an.frequencyBinCount), prev = new Float32Array(an.frequencyBinCount);
  const peak = { level: 1e-3, flux: 1e-3, bands: new Array(8).fill(1e-3) };
  const hz = (bin: number) => (bin * ctx.sampleRate) / an.fftSize;
  // Band edges, log-spaced from 20 Hz to 20 kHz (as the offline analysis).
  const edges = Array.from({ length: 9 }, (_, i) => 20 * Math.pow(1000, i / 8));
  let fluxAvg = 0, lastOnset = 0;
  const timer = setInterval(() => {
    an.getFloatTimeDomainData(time);
    an.getFloatFrequencyData(freq);
    let sq = 0;
    for (const v of time) sq += v * v;
    const rms = Math.sqrt(sq / time.length);
    const bands = new Array(8).fill(0), counts = new Array(8).fill(0);
    let flux = 0;
    for (let i = 1; i < freq.length; i++) {
      const mag = Math.pow(10, freq[i] / 20), f = hz(i);
      flux += Math.max(0, mag - prev[i]);
      prev[i] = mag;
      const b = edges.findIndex((e, j) => j < 8 && f >= e && f < edges[j + 1]);
      if (b >= 0) { bands[b] += mag; counts[b]++; }
    }
    const norm = (v: number, k: keyof typeof peak | number) => {
      const pk = typeof k === 'number' ? peak.bands : null;
      const cur = pk ? pk[k as number] : (peak[k as 'level' | 'flux']);
      const next = Math.max(v, cur * 0.999, 1e-4);
      if (pk) pk[k as number] = next; else peak[k as 'level' | 'flux'] = next;
      return Math.min(1, v / next);
    };
    live.level = norm(rms, 'level');
    live.flux = norm(flux, 'flux');
    live.bands = bands.map((v, i) => norm(counts[i] ? v / counts[i] : 0, i));
    // Onset: flux well above its running average, at most every 100 ms.
    fluxAvg = fluxAvg * 0.95 + flux * 0.05;
    const now = performance.now();
    live.onset = flux > fluxAvg * 1.8 + 1e-3 && now - lastOnset > 100 ? 1 : 0;
    if (live.onset) {
      lastOnset = now;
      live.onsets++;
      for (const fn of onsetHandlers) fn();
    }
    store.setState({ liveLevel: live.level });
  }, 10);
  audio = { ctx, stream, timer };
  store.setState({ liveAudio: true });
}

export function stopAudioInput() {
  if (!audio) return;
  clearInterval(audio.timer);
  for (const t of audio.stream.getTracks()) t.stop();
  void audio.ctx.close();
  audio = null;
  store.setState({ liveAudio: false, liveLevel: 0 });
}

export { LIVE_TRACK };

// ---------- recipe keys ----------

/** While performing, keys 1–6 load a recipe onto the selected clip (the recipe menu's order). */
export function recipeKey(n: number, recipes: string[]) {
  const s = store.getState(), clip = s.clipId ?? currentComp(s).tracks[0]?.clips[0]?.id;
  const recipe = recipes[n - 1];
  if (!clip || !recipe) return false;
  if (tryRun('recipe.apply', { clip, recipe }) === undefined && !store.getState().project.comps.some((c) => c.tracks.some((t) => t.clips.some((k) => k.id === clip)))) return false;
  actions.endGesture();
  setStatus(`Recipe ${n}: ${recipe}`);
  return true;
}
