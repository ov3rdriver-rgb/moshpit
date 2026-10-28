// GPU host backed by WebGL2 on an OffscreenCanvas: runs effect shaders in workers. Frames are RGBA8 textures
// whose row 0 is the frame's top row (the engine never shows GL output directly, so nothing is flipped).
import type { Frame, Gpu, GpuData, GpuImage } from '../src/types';

const VERT = `#version 300 es
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const HEAD = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
uniform sampler2D src;
uniform vec2 size;
out vec4 o;
ivec2 px() { return ivec2(gl_FragCoord.xy); }
int wrapi(int v, int n) { return ((v % n) + n) % n; }
vec4 at(int x, int y) { return texelFetch(src, ivec2(wrapi(x, int(size.x)), wrapi(y, int(size.y))), 0); }
`;

interface Img extends GpuImage {
  tex: WebGLTexture;
  fb: WebGLFramebuffer;
}

/** A WebGL2 GPU, or null where WebGL2 isn't available (the engine then runs every effect on the CPU). */
export function createWebglGpu(): Gpu | null {
  let gl: WebGL2RenderingContext | null = null;
  try {
    gl = new OffscreenCanvas(1, 1).getContext('webgl2', { antialias: false, depth: false, premultipliedAlpha: false, preserveDrawingBuffer: false });
  } catch {
    return null;
  }
  return gl ? make(gl) : null;
}

function make(gl: WebGL2RenderingContext): Gpu {
  const programs = new Map<string, { prog: WebGLProgram; loc: Map<string, WebGLUniformLocation | null> }>();
  const free: Img[] = [];
  const dataTex: WebGLTexture[] = [];
  gl.bindVertexArray(gl.createVertexArray());
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  gl.pixelStorei(gl.PACK_ALIGNMENT, 1);

  const compile = (type: number, src: string) => {
    const sh = gl.createShader(type)!;
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(`Shader: ${gl.getShaderInfoLog(sh)}`);
    return sh;
  };
  const program = (id: string, frag: string) => {
    let p = programs.get(id);
    if (p) return p;
    const prog = gl.createProgram()!;
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, VERT));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, HEAD + frag));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error(`Shader ${id}: ${gl.getProgramInfoLog(prog)}`);
    p = { prog, loc: new Map() };
    programs.set(id, p);
    return p;
  };

  const image = (w: number, h: number): Img => {
    const i = free.findIndex((f) => f.width === w && f.height === h);
    if (i >= 0) return free.splice(i, 1)[0];
    const tex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, w, h);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
    const fb = gl.createFramebuffer()!;
    gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
    return { width: w, height: h, tex, fb };
  };

  return {
    upload(f: Frame) {
      const img = image(f.width, f.height);
      gl.bindTexture(gl.TEXTURE_2D, img.tex);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, f.width, f.height, gl.RGBA, gl.UNSIGNED_BYTE, f.data);
      return img;
    },
    download(g: GpuImage) {
      const img = g as Img, data = new Uint8ClampedArray(img.width * img.height * 4);
      gl.bindFramebuffer(gl.FRAMEBUFFER, img.fb);
      gl.readPixels(0, 0, img.width, img.height, gl.RGBA, gl.UNSIGNED_BYTE, data);
      return { width: img.width, height: img.height, data };
    },
    run(g: GpuImage, shader: { id: string; frag: string }, uniforms: Record<string, number | number[]>, data: GpuData[] = [], inputs: GpuImage[] = []) {
      const input = g as Img, out = image(input.width, input.height), p = program(shader.id, shader.frag);
      gl.useProgram(p.prog);
      const loc = (name: string) => {
        if (!p.loc.has(name)) p.loc.set(name, gl.getUniformLocation(p.prog, name));
        return p.loc.get(name)!;
      };
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, input.tex);
      gl.uniform1i(loc('src'), 0);
      gl.uniform2f(loc('size'), input.width, input.height);
      data.forEach((d, i) => {
        dataTex[i] ??= gl.createTexture()!;
        gl.activeTexture(gl.TEXTURE1 + i);
        gl.bindTexture(gl.TEXTURE_2D, dataTex[i]);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, d.width, d.height ?? 1, 0, gl.RGBA, gl.FLOAT, d.data);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.uniform1i(loc(`data${i}`), 1 + i);
      });
      inputs.forEach((im, i) => {
        gl.activeTexture(gl.TEXTURE1 + data.length + i);
        gl.bindTexture(gl.TEXTURE_2D, (im as Img).tex);
        gl.uniform1i(loc(`src${i + 1}`), 1 + data.length + i);
      });
      for (const [name, v] of Object.entries(uniforms)) {
        const l = loc(name);
        if (!l) continue;
        if (typeof v === 'number') gl.uniform1f(l, v);
        else if (v.length === 2) gl.uniform2fv(l, v);
        else if (v.length === 3) gl.uniform3fv(l, v);
        else gl.uniform4fv(l, v);
      }
      gl.bindFramebuffer(gl.FRAMEBUFFER, out.fb);
      gl.viewport(0, 0, out.width, out.height);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      return out;
    },
    release(g: GpuImage) {
      free.push(g as Img);
      // Keep a few spare textures per size; drop the rest.
      while (free.length > 8) {
        const f = free.shift()!;
        gl.deleteTexture(f.tex);
        gl.deleteFramebuffer(f.fb);
      }
    },
  };
}
