// Transitions on edit points. A transition sits on the clip before a cut and plays over the first frames of the
// clip after it: the outgoing clip carries on underneath (its post-roll), and the incoming one is the picture
// the cut lands on. Dissolve and wipe are the classic pair; bleed, stutter and slit-scan are the Moshpit ones.
// A transition is rendered like a mosh clip the timeline makes for itself: both clips rendered in full, then
// one short per-pixel pass here. Everything is a pure function of the two pictures, the frame index and the seed.
import { motionField } from './effects/motion';
import { hashStr, mulberry32 } from './rng';
import type { Frame, Gpu } from './types';
import { makeFrame, wrap } from './util';

/** Dissolve and wipe in one shader: a per-pixel mix of the outgoing (src1) into the incoming (src) picture. */
const MIX_FRAG = `
uniform sampler2D src1;
uniform float t, mode, dir, soft;
void main() {
  ivec2 p = px();
  vec4 A = texelFetch(src1, p, 0), B = texelFetch(src, p, 0);
  float w = t;
  if (mode > 0.5) {
    bool vertical = dir > 1.5;
    float N = vertical ? size.y : size.x, n = vertical ? float(p.y) : float(p.x);
    float m = (dir == 1.0 || dir == 3.0) ? N - 1.0 - n : n;
    float edge = t * (N + soft) - soft;
    w = clamp((edge + soft - m) / soft, 0.0, 1.0);
  }
  o = A + (B - A) * w;
}`;
const DIRS: TransitionDir[] = ['right', 'left', 'down', 'up'];

/** A dissolve or wipe frame on the GPU (the same mix as the CPU path, to within rounding). */
function gpuMix(gpu: Gpu, tr: Transition, a: Frame, b: Frame, t: number): Frame {
  const W = b.width, H = b.height, dir = tr.dir ?? 'right', vertical = dir === 'down' || dir === 'up';
  const soft = Math.max(1, (vertical ? H : W) * 0.1);
  const ga = gpu.upload(a), gb = gpu.upload(b);
  const out = gpu.run(gb, { id: 'transition-mix', frag: MIX_FRAG }, { t, mode: tr.type === 'wipe' ? 1 : 0, dir: Math.max(0, DIRS.indexOf(dir)), soft }, [], [ga]);
  gpu.release(ga);
  gpu.release(gb);
  const img = gpu.download(out);
  gpu.release(out);
  return img;
}

export const TRANSITION_TYPES = ['dissolve', 'wipe', 'bleed', 'stutter', 'slitscan'] as const;
export type TransitionType = (typeof TRANSITION_TYPES)[number];

/** A transition from a clip into the clip that starts where it ends, over the next clip's first `length` frames. */
export interface Transition {
  type: TransitionType;
  /** Frames, from the cut. */
  length: number;
  /** Wipe and slit-scan: which way the edge travels (default: left to right). */
  dir?: TransitionDir;
}

export const TRANSITION_DIRS = ['right', 'left', 'down', 'up'] as const;
export type TransitionDir = (typeof TRANSITION_DIRS)[number];
/** Whether a transition type has a direction. */
export const transitionDirected = (type: TransitionType) => type === 'wipe' || type === 'slitscan';

export const TRANSITIONS: Record<TransitionType, { label: string; help: string }> = {
  dissolve: { label: 'Dissolve', help: 'A crossfade: the outgoing picture fades into the incoming one.' },
  wipe: { label: 'Wipe', help: 'A soft edge sweeps across (pick the direction), revealing the incoming picture.' },
  bleed: { label: 'Mosh bleed', help: 'A datamosh across the cut: the incoming clip\'s motion drags the outgoing picture along, and fresh blocks of the new picture arrive until it has taken over. The real broken-keyframe look.' },
  stutter: { label: 'Stutter cut', help: 'The cut repeats: the two pictures alternate, the incoming one holding longer each time until it stays.' },
  slitscan: { label: 'Slit-scan wipe', help: 'A slit sweeps across (pick the direction); each line freezes the incoming picture as the slit passes, so the new clip arrives smeared across time.' },
};

/** Transitions that build on their own previous frame (a host plays them in order, or re-renders back to the cut). */
export const transitionMemory = (type: TransitionType) => type === 'bleed' || type === 'slitscan';

/** The longest a transition can be, in frames. */
export const MAX_TRANSITION = 600;

/**
 * One frame of a transition, `i` frames after the cut (0 ≤ i < length): `a` is the outgoing clip played on past
 * its end, `b` the incoming clip, `prev` the transition's own previous frame (the outgoing clip's last frame at
 * i = 0) and `bPrev` the incoming clip's previous frame (for motion; the same as `prev` at i = 0). Null pictures
 * are missing ones (a disabled clip, a history frame not decoded): the other picture shows. With a `gpu`, dissolve
 * and wipe run as one shader pass; the rest stay on the CPU.
 */
export function renderTransition(tr: Transition, a: Frame | null, b: Frame | null, prev: Frame | null, bPrev: Frame | null, i: number, seed: number, gpu?: Gpu): Frame | null {
  if (!a || !b) return b ?? a;
  const W = b.width, H = b.height, L = Math.max(1, tr.length), t = Math.min(1, (i + 1) / L);
  if (a.width !== W || a.height !== H) return b;
  if (gpu && (tr.type === 'dissolve' || tr.type === 'wipe')) return gpuMix(gpu, tr, a, b, t);
  const A = a.data, B = b.data, out = new Uint8ClampedArray(W * H * 4);
  switch (tr.type) {
    case 'dissolve': {
      for (let j = 0; j < out.length; j++) out[j] = A[j] + (B[j] - A[j]) * t;
      return makeFrame(W, H, out);
    }
    case 'wipe': {
      // A soft edge a tenth of the span wide, fully across at the end, travelling in the chosen direction.
      const dir = tr.dir ?? 'right', vertical = dir === 'down' || dir === 'up', N = vertical ? H : W;
      const soft = Math.max(1, N * 0.1), edge = t * (N + soft) - soft;
      const wgt = new Float32Array(N);
      for (let n = 0; n < N; n++) {
        const m = dir === 'left' || dir === 'up' ? N - 1 - n : n;
        wgt[n] = Math.max(0, Math.min(1, (edge + soft - m) / soft));
      }
      for (let y = 0; y < H; y++)
        for (let x = 0; x < W; x++) {
          const j = (y * W + x) * 4, w = wgt[vertical ? y : x];
          out[j] = A[j] + (B[j] - A[j]) * w;
          out[j + 1] = A[j + 1] + (B[j + 1] - A[j + 1]) * w;
          out[j + 2] = A[j + 2] + (B[j + 2] - A[j + 2]) * w;
          out[j + 3] = A[j + 3] + (B[j + 3] - A[j + 3]) * w;
        }
      return makeFrame(W, H, out);
    }
    case 'stutter': {
      // Pulse-width: in each period the incoming picture holds for a share that grows to all of it.
      const P = Math.max(2, Math.round(L / 4)), phase = i % P;
      return phase < Math.round(P * t) ? b : a;
    }
    case 'bleed': {
      // The previous output moves along the incoming clip's motion (at the cut: the new picture's blocks matched
      // in the old one, as a decoder would with the keyframe dropped); blocks refresh from the new picture with a
      // chance that climbs to certainty on the last frame.
      const from = prev && prev.width === W && prev.height === H ? prev : a;
      const ref = bPrev && bPrev.width === W && bPrev.height === H ? bPrev : from;
      const k = Math.max(W, H) / 1024, Bk = Math.max(2, Math.round(16 * k)), R = Math.max(1, Math.round(16 * k)), s = Math.max(1, Math.round(Bk / 4));
      const field = motionField(ref, b, Bk, R, s);
      const pick = mulberry32(hashStr(`${seed}:${i}`)), refresh = t * t;
      const old = new Uint32Array(from.data.buffer, from.data.byteOffset, W * H), cur = new Uint32Array(B.buffer, B.byteOffset, W * H);
      const next = new Uint32Array(out.buffer);
      let bi = 0;
      for (let by = 0; by < H; by += Bk)
        for (let bx = 0; bx < W; bx += Bk, bi++) {
          const fresh = i === L - 1 || pick() < refresh;
          const mx = Math.round(field[bi * 2] * s), my = Math.round(field[bi * 2 + 1] * s);
          const bw = Math.min(Bk, W - bx), sx = wrap(bx + mx, W), split = Math.min(bw, W - sx);
          for (let y = by; y < Math.min(H, by + Bk); y++) {
            const d = y * W + bx;
            if (fresh) next.set(cur.subarray(d, d + bw), d);
            else {
              const row = wrap(y + my, H) * W;
              next.set(old.subarray(row + sx, row + sx + split), d);
              if (split < bw) next.set(old.subarray(row, row + bw - split), d + split);
            }
          }
        }
      return makeFrame(W, H, out);
    }
    case 'slitscan': {
      // Lines the slit has passed keep what they froze; the slit's own lines take the new picture now; the rest
      // is still the outgoing clip. The slit travels in the chosen direction.
      const from = prev && prev.width === W && prev.height === H ? prev : a;
      const dir = tr.dir ?? 'right', vertical = dir === 'down' || dir === 'up', N = vertical ? H : W;
      const n0 = Math.floor((i / L) * N), n1 = Math.max(n0 + 1, Math.floor(t * N));
      const P = from.data;
      // Which picture a line (column or row) index along the travel shows: passed, slit, or not yet.
      const pick = (n: number) => { const m = dir === 'left' || dir === 'up' ? N - 1 - n : n; return m < n0 ? P : m < n1 ? B : A; };
      if (vertical) for (let y = 0; y < H; y++) { const r = y * W * 4; out.set(pick(y).subarray(r, r + W * 4), r); }
      else {
        const cols: Uint8ClampedArray[] = [];
        for (let x = 0; x < W; x++) cols.push(pick(x));
        for (let y = 0; y < H; y++)
          for (let x = 0; x < W; x++) {
            const j = (y * W + x) * 4, S = cols[x];
            out[j] = S[j]; out[j + 1] = S[j + 1]; out[j + 2] = S[j + 2]; out[j + 3] = S[j + 3];
          }
      }
      return makeFrame(W, H, out);
    }
  }
}
