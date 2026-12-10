//! Video pictures placed on the GPU: a decoded picture (Y'CbCr planes as the decoder gives them, or RGBA) is
//! converted to RGB, scaled and placed into a W×H frame by a clip's Fit (centre, size, turn) in one compute pass,
//! instead of converting the whole picture on the CPU, scaling it to cover the frame, then fitting it again. It is
//! safe to share between render threads (`Arc<VideoGpu>`): it holds only the device, the queue and the pipeline.

use engine::Frame;
use std::sync::Arc;

/// Counts and milliseconds of the video GPU's work (`MOSHPIT_STAGE_STATS`), by name.
static STATS: std::sync::Mutex<std::collections::BTreeMap<&'static str, [f64; 2]>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Whether `MOSHPIT_STAGE_STATS` asks for counts.
pub fn stats_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MOSHPIT_STAGE_STATS").is_some())
}

/// Count one piece of work and the milliseconds since `t0`.
pub fn note(what: &'static str, t0: std::time::Instant) {
    if stats_on() {
        let mut g = STATS.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.entry(what).or_insert([0.0; 2]);
        e[0] += 1.0;
        e[1] += t0.elapsed().as_secs_f64() * 1000.0;
    }
}

/// The counts `MOSHPIT_STAGE_STATS` keeps, as a line.
pub fn stats() -> String {
    let g = STATS.lock().unwrap_or_else(|e| e.into_inner());
    g.iter().map(|(k, e)| format!("{k}: {} ({:.1} ms each)", e[0], e[1] / e[0].max(1.0))).collect::<Vec<_>>().join("; ")
}

/// A decoded picture.
pub enum Picture<'a> {
    /// Straight-alpha RGBA8.
    Rgba { width: usize, height: usize, data: &'a [u8] },
    /// 8-bit planar Y'CbCr: the chroma planes are `cw`×`ch`. `coeffs` turn it into R'G'B' 0–255 as FilmCraft's
    /// display conversion does: (luma scale, luma offset, Cr→R, Cr→G, Cb→G, Cb→B).
    Yuv { width: usize, height: usize, y: &'a [u8], u: &'a [u8], v: &'a [u8], cw: usize, ch: usize, coeffs: [f32; 6] },
}

impl Picture<'_> {
    pub fn size(&self) -> (usize, usize) {
        match self {
            Picture::Rgba { width, height, .. } | Picture::Yuv { width, height, .. } => (*width, *height),
        }
    }
}

/// Where the picture goes in the frame, as `engine::pipeline::fit_rect` gives it: its centre, its size and its
/// turn (radians), in frame pixels.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub cx: f64,
    pub cy: f64,
    pub rw: f64,
    pub rh: f64,
    pub rot: f64,
}

pub struct VideoGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    collage_layout: wgpu::BindGroupLayout,
    collage: wgpu::ComputePipeline,
    blend_layout: wgpu::BindGroupLayout,
    blend: wgpu::ComputePipeline,
    sampler: wgpu::Sampler,
    dummy: wgpu::Texture,
    /// The adapter's name and backend.
    pub adapter: String,
}

const SHADER: &str = r#"
struct U { a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, d: vec4<f32> };
// a: centre x, centre y, cos, sin   b: width, height (placed), taps, -
// c: mode (0 RGBA, 1 YUV), luma scale, luma offset, Cr→R   d: Cr→G, Cb→G, Cb→B, -
@group(0) @binding(0) var ty: texture_2d<f32>;
@group(0) @binding(1) var tu: texture_2d<f32>;
@group(0) @binding(2) var tv: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;
@group(0) @binding(4) var<uniform> u: U;
@group(0) @binding(5) var dst: texture_storage_2d<rgba8unorm, write>;

fn picture(p: vec2<f32>) -> vec4<f32> {
  if (u.c.x < 0.5) { return textureSampleLevel(ty, smp, p, 0.0); }
  let y = textureSampleLevel(ty, smp, p, 0.0).r * 255.0;
  let cb = textureSampleLevel(tu, smp, p, 0.0).r * 255.0 - 128.0;
  let cr = textureSampleLevel(tv, smp, p, 0.0).r * 255.0 - 128.0;
  let l = (y - u.c.z) * u.c.y;
  let rgb = vec3<f32>(l + u.c.w * cr, l - u.d.x * cr - u.d.y * cb, l + u.d.z * cb);
  return vec4<f32>(clamp(rgb / 255.0, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

@compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) g: vec3<u32>) {
  let s = textureDimensions(dst);
  if (g.x >= s.x || g.y >= s.y) { return; }
  let taps = i32(u.b.z);
  var acc = vec4<f32>(0.0);
  for (var j = 0; j < taps; j++) {
    for (var i = 0; i < taps; i++) {
      let p = vec2<f32>(f32(g.x) + (f32(i) + 0.5) / f32(taps), f32(g.y) + (f32(j) + 0.5) / f32(taps));
      let d = p - u.a.xy;
      let q = vec2<f32>(d.x * u.a.z + d.y * u.a.w, -d.x * u.a.w + d.y * u.a.z);
      let r = q / u.b.xy + vec2<f32>(0.5);
      if (r.x >= 0.0 && r.y >= 0.0 && r.x <= 1.0 && r.y <= 1.0) {
        let c = picture(r);
        acc += vec4<f32>(c.rgb * c.a, c.a);
      }
    }
  }
  acc = acc / f32(taps * taps);
  var rgb = vec3<f32>(0.0);
  if (acc.a > 0.0) { rgb = acc.rgb / acc.a; }
  textureStore(dst, vec2<i32>(g.xy), vec4<f32>(rgb, acc.a));
}
"#;

/// The collage base mix: every piece over the ones before it (source-over), each a box of one source's pixels,
/// sampled bilinearly as the canvas draws them.
const COLLAGE: &str = r#"
struct P { a: vec4<f32>, b: vec4<f32>, c: vec4<f32> };
// a: centre x, centre y, cos, sin   b: box width, box height, source x, source y   c: source width, height, layer, -
struct U { n: u32, w: u32, h: u32, pad: u32 };
@group(0) @binding(0) var src: texture_2d_array<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> u: U;
@group(0) @binding(3) var<storage, read> ps: array<P>;
@group(0) @binding(4) var dst: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) g: vec3<u32>) {
  if (g.x >= u.w || g.y >= u.h) { return; }
  let p = vec2<f32>(f32(g.x) + 0.5, f32(g.y) + 0.5);
  let size = vec2<f32>(f32(u.w), f32(u.h));
  var acc = vec4<f32>(0.0);
  for (var i = 0u; i < u.n; i++) {
    let q = ps[i];
    let d = p - q.a.xy;
    let l = vec2<f32>(d.x * q.a.z + d.y * q.a.w, -d.x * q.a.w + d.y * q.a.z);
    let r = l / q.b.xy + vec2<f32>(0.5);
    if (r.x >= 0.0 && r.y >= 0.0 && r.x < 1.0 && r.y < 1.0) {
      let s = (q.b.zw + r * q.c.xy) / size;
      let c = textureSampleLevel(src, smp, s, i32(q.c.z), 0.0);
      let pm = vec4<f32>(c.rgb * c.a, c.a);
      acc = pm + acc * (1.0 - pm.a);
    }
  }
  var rgb = vec3<f32>(0.0);
  if (acc.a > 0.0) { rgb = acc.rgb / acc.a; }
  textureStore(dst, vec2<i32>(g.xy), vec4<f32>(rgb, acc.a));
}
"#;

/// Track blending: the effect kernels' own blend (kernels.wgsl, tested against the canvas there), as a shader of
/// its own: the layer (`src`) over the composite (`src1`) with a mode and an opacity.
fn blend_source() -> String {
    let k = include_str!("kernels.wgsl");
    let (a, b) = (k.find("// ---------- blend").expect("blend in kernels.wgsl"), k.find("// ---------- transition mix").expect("mix in kernels.wgsl"));
    format!(
        "@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;
struct Uniforms {{ v: array<vec4<f32>, 4> }};
@group(0) @binding(2) var<uniform> u: Uniforms;
@group(0) @binding(4) var src1: texture_2d<f32>;
fn uf(i: u32) -> f32 {{ return u.v[i / 4u][i % 4u]; }}
fn texel(p: vec2<i32>) -> vec4<f32> {{ return textureLoad(src, p, 0); }}
{}
@compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) g: vec3<u32>) {{
  let s = vec2<i32>(textureDimensions(src));
  if (i32(g.x) >= s.x || i32(g.y) >= s.y) {{ return; }}
  let p = vec2<i32>(g.xy);
  textureStore(dst, p, k_blend(p));
}}
",
        &k[a..b]
    )
}

/// The track blends the GPU draws (kernels.wgsl's mode numbers).
pub const BLENDS: [&str; 10] = ["normal", "screen", "multiply", "difference", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"];

impl VideoGpu {
    /// A GPU device of its own, or None where there is none (or `MOSHPIT_GPU=off`).
    pub fn new() -> Option<Arc<VideoGpu>> {
        if std::env::var("MOSHPIT_GPU").is_ok_and(|v| v == "off" || v == "0") {
            return None;
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .ok()?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return None; // a software rasteriser is no faster than the CPU path
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("video"), ..Default::default() })).ok()?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("video"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video"),
            entries: &[
                tex(0),
                tex(1),
                tex(2),
                entry(3, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(4, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(5, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba8Unorm, view_dimension: wgpu::TextureViewDimension::D2 }),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("video"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("video"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let cmod = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("collage"), source: wgpu::ShaderSource::Wgsl(COLLAGE.into()) });
        let collage_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("collage"),
            entries: &[
                entry(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(3, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
                entry(4, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba8Unorm, view_dimension: wgpu::TextureViewDimension::D2 }),
            ],
        });
        let cpl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("collage"), bind_group_layouts: &[Some(&collage_layout)], immediate_size: 0 });
        let collage = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("collage"),
            layout: Some(&cpl),
            module: &cmod,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bmod = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blend"), source: wgpu::ShaderSource::Wgsl(blend_source().into()) });
        let blend_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blend"),
            entries: &[
                entry(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(1, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba8Unorm, view_dimension: wgpu::TextureViewDimension::D2 }),
                entry(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(4, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
            ],
        });
        let bpl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blend"), bind_group_layouts: &[Some(&blend_layout)], immediate_size: 0 });
        let blend = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("blend"),
            layout: Some(&bpl),
            module: &bmod,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let dummy = texture(&device, 1, 1, wgpu::TextureFormat::R8Unorm, false);
        Some(Arc::new(VideoGpu { device, queue, layout, pipeline, collage_layout, collage, blend_layout, blend, sampler, dummy, adapter: format!("{} ({:?})", info.name, info.backend) }))
    }

    /// The picture converted, scaled and placed into a `w`×`h` frame (transparent where it doesn't reach).
    pub fn place(&self, pic: &Picture, w: usize, h: usize, at: &Place) -> Frame {
        let t0 = std::time::Instant::now();
        let out = texture(&self.device, w, h, wgpu::TextureFormat::Rgba8Unorm, true);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.place_pass(&mut enc, pic, w, h, at, &out.create_view(&Default::default()));
        note("place: record", t0);
        let f = self.finish(enc, &out, w, h);
        note("place", t0);
        f
    }

    /// Several pictures placed and combined by a clip's mix plan in one go, on the card: each placed into a layer
    /// of one texture, the pieces drawn from those layers, and only the result read back (one copy each way per
    /// clip, rather than every picture back and up again).
    pub fn place_and_mix(&self, pics: &[(Picture, Place)], w: usize, h: usize, plan: &engine::basemix::MixPlan) -> Frame {
        use engine::basemix::MixPlan;
        let pieces = match plan {
            MixPlan::Single(i) => {
                let (pic, at) = &pics[*i % pics.len()];
                return self.place(pic, w, h, at);
            }
            MixPlan::Pieces(p) => p,
        };
        let arr = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("placed sources"),
            size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: pics.len().max(1) as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        for (i, (pic, at)) in pics.iter().enumerate() {
            let layer = arr.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: i as u32,
                array_layer_count: Some(1),
                ..Default::default()
            });
            self.place_pass(&mut enc, pic, w, h, at, &layer);
        }
        let out = texture(&self.device, w, h, wgpu::TextureFormat::Rgba8Unorm, true);
        let all = arr.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        self.collage_pass(&mut enc, &all, pieces, w, h, &out.create_view(&Default::default()));
        self.finish(enc, &out, w, h)
    }

    /// Records the pass placing one picture into `out` (a `w`×`h` view).
    fn place_pass(&self, enc: &mut wgpu::CommandEncoder, pic: &Picture, w: usize, h: usize, at: &Place, out: &wgpu::TextureView) {
        let (sw, sh) = pic.size();
        let (planes, mode, k) = match pic {
            Picture::Rgba { width, height, data } => (vec![self.upload(data, *width, *height, wgpu::TextureFormat::Rgba8Unorm, 4)], 0.0, [0.0; 6]),
            Picture::Yuv { width, height, y, u, v, cw, ch, coeffs } => (
                vec![
                    self.upload(y, *width, *height, wgpu::TextureFormat::R8Unorm, 1),
                    self.upload(u, *cw, *ch, wgpu::TextureFormat::R8Unorm, 1),
                    self.upload(v, *cw, *ch, wgpu::TextureFormat::R8Unorm, 1),
                ],
                1.0,
                *coeffs,
            ),
        };
        // Enough samples per output pixel that a picture shrunk a lot still averages what it covers.
        let shrink = (sw as f64 / at.rw.abs().max(1e-6)).max(sh as f64 / at.rh.abs().max(1e-6));
        let taps = shrink.ceil().clamp(2.0, 4.0) as f32;
        let (s, c) = at.rot.sin_cos();
        let uniforms: [f32; 16] = [
            at.cx as f32, at.cy as f32, c as f32, s as f32,
            at.rw as f32, at.rh as f32, taps, 0.0,
            mode, k[0], k[1], k[2],
            k[3], k[4], k[5], 0.0,
        ];
        let ub = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("video"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&ub, 0, bytemuck::cast_slice(&uniforms));
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (v0, v1, v2) = (view(&planes[0]), view(planes.get(1).unwrap_or(&self.dummy)), view(planes.get(2).unwrap_or(&self.dummy)));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("video"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&v0) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&v1) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&v2) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: ub.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(out) },
            ],
        });
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups((w as u32).div_ceil(8), (h as u32).div_ceil(8), 1);
    }

    /// A collage of `srcs` (each `w`×`h`) from its pieces, in order, each over the ones before.
    pub fn collage(&self, srcs: &[&Frame], pieces: &[engine::basemix::Piece], w: usize, h: usize) -> Frame {
        let layers = srcs.len().max(1);
        let arr = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("collage sources"),
            size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: layers as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (i, f) in srcs.iter().enumerate() {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &arr, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: i as u32 }, aspect: wgpu::TextureAspect::All },
                &f.data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((w * 4) as u32), rows_per_image: Some(h as u32) },
                wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
            );
        }
        let out = texture(&self.device, w, h, wgpu::TextureFormat::Rgba8Unorm, true);
        let all = arr.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.collage_pass(&mut enc, &all, pieces, w, h, &out.create_view(&Default::default()));
        self.finish(enc, &out, w, h)
    }

    /// Records the pass drawing `pieces` from the layers of `srcs` into `out`.
    fn collage_pass(&self, enc: &mut wgpu::CommandEncoder, srcs: &wgpu::TextureView, pieces: &[engine::basemix::Piece], w: usize, h: usize, out: &wgpu::TextureView) {
        let mut data: Vec<f32> = Vec::with_capacity(pieces.len().max(1) * 12);
        for p in pieces {
            let (s, c) = p.rot.sin_cos();
            data.extend([p.tx, p.ty, c, s, p.ow, p.oh, p.sx, p.sy, p.sw, p.sh, p.src as f64, 0.0].map(|v| v as f32));
        }
        if data.is_empty() {
            data = vec![0.0; 12];
        }
        let pb = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("pieces"), size: (data.len() * 4) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&pb, 0, bytemuck::cast_slice(&data));
        let u: [u32; 4] = [pieces.len() as u32, w as u32, h as u32, 0];
        let ub = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("collage"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&ub, 0, bytemuck::cast_slice(&u));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("collage"),
            layout: &self.collage_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(srcs) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: ub.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: pb.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(out) },
            ],
        });
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&self.collage);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups((w as u32).div_ceil(8), (h as u32).div_ceil(8), 1);
    }
    /// `layer` over `below` with a track blend (one of `BLENDS`) and an opacity. None for another blend.
    pub fn blend(&self, below: &Frame, layer: &Frame, mode: &str, opacity: f64) -> Option<Frame> {
        let m = BLENDS.iter().position(|b| *b == mode)?;
        if below.width != layer.width || below.height != layer.height {
            return None;
        }
        let (w, h) = (layer.width, layer.height);
        let t0 = std::time::Instant::now();
        let (tl, tb) = (self.upload(&layer.data, w, h, wgpu::TextureFormat::Rgba8Unorm, 4), self.upload(&below.data, w, h, wgpu::TextureFormat::Rgba8Unorm, 4));
        let mut u = [0f32; 16];
        u[0] = m as f32;
        u[1] = opacity.clamp(0.0, 1.0) as f32;
        let ub = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("blend"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&ub, 0, bytemuck::cast_slice(&u));
        let out = texture(&self.device, w, h, wgpu::TextureFormat::Rgba8Unorm, true);
        let (vl, vb, vo) = (tl.create_view(&Default::default()), tb.create_view(&Default::default()), out.create_view(&Default::default()));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blend"),
            layout: &self.blend_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&vl) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&vo) },
                wgpu::BindGroupEntry { binding: 2, resource: ub.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&vb) },
            ],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.blend);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups((w as u32).div_ceil(8), (h as u32).div_ceil(8), 1);
        }
        note("blend: record", t0);
        let f = self.finish(enc, &out, w, h);
        note("blend", t0);
        Some(f)
    }

    /// Copy `out` back after the passes in `enc`, and wait for it.
    fn finish(&self, mut enc: wgpu::CommandEncoder, out: &wgpu::Texture, w: usize, h: usize) -> Frame {
        let row = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: out, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: Some(h as u32) } },
            wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        );
        let t0 = std::time::Instant::now();
        self.queue.submit([enc.finish()]);
        note("finish: submit", t0);
        let t0 = std::time::Instant::now();
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let mut px = vec![0u8; w * h * 4];
        loop {
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            match rx.try_recv() {
                Ok(Ok(())) => break,
                // Another thread's poll may not have run this one's callback yet: poll again.
                Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                _ => return Frame::from_data(w, h, px),
            }
        }
        note("finish: wait", t0);
        let t0 = std::time::Instant::now();
        if let Ok(data) = slice.get_mapped_range() {
            for y in 0..h {
                px[y * w * 4..(y + 1) * w * 4].copy_from_slice(&data[y * row..y * row + w * 4]);
            }
        }
        note("finish: copy", t0);
        Frame::from_data(w, h, px)
    }
    fn upload(&self, data: &[u8], w: usize, h: usize, format: wgpu::TextureFormat, bpp: usize) -> wgpu::Texture {
        let t = texture(&self.device, w, h, format, false);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &data[..w * h * bpp],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((w * bpp) as u32), rows_per_image: Some(h as u32) },
            wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        );
        t
    }
}

fn texture(device: &wgpu::Device, w: usize, h: usize, format: wgpu::TextureFormat, out: bool) -> wgpu::Texture {
    let usage = if out { wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST };
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w.max(1) as u32, height: h.max(1) as u32, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// The video GPU as the engine's `Gpu`, shared by render threads: it draws the collage, blocks and strips base
/// mixes and blends tracks. It has no effect
/// kernels (those stay on the CPU here), so the chain never hands it pictures.
pub struct Mixer(pub Arc<VideoGpu>);

impl engine::gpu::Gpu for Mixer {
    fn supports(&self, _: &str) -> bool {
        false
    }
    fn upload(&self, f: &Frame) -> engine::gpu::GpuImage {
        // Never called (no kernels); kept whole for the trait.
        let _ = f;
        engine::gpu::GpuImage { id: 0, width: f.width, height: f.height }
    }
    fn download(&self, img: &engine::gpu::GpuImage) -> Frame {
        Frame::new(img.width, img.height)
    }
    fn release(&self, _: engine::gpu::GpuImage) {}
    fn composite(&self, acc: &Frame, layer: &Frame, blend: &str, opacity: f64) -> Option<Frame> {
        self.0.blend(acc, layer, blend, opacity)
    }
    fn apply(&self, img: &engine::gpu::GpuImage, _: &str, _: &engine::params::Params, _: &mut engine::effect::Ctx, _: Option<&Frame>) -> engine::gpu::GpuImage {
        engine::gpu::GpuImage { id: img.id, width: img.width, height: img.height }
    }
    fn base_mix(&self, srcs: &[engine::effect::Source], w: usize, h: usize, rng: &mut engine::rng::Rng, b: &engine::params::Params, k: f64) -> Option<Frame> {
        if !matches!(b.str("mode"), "collage" | "blocks" | "strips") || srcs.is_empty() || srcs.iter().any(|s| s.frame.width != w || s.frame.height != h) || srcs.len() > 256 {
            return None;
        }
        let pieces = match b.str("mode") {
            "collage" => engine::basemix::collage_pieces(srcs.len(), w, h, rng, b, k),
            "blocks" => engine::basemix::blocks_pieces(srcs.len(), w, h, rng, b),
            _ => engine::basemix::strips_pieces(srcs.len(), w, h, rng, b),
        };
        let frames: Vec<&Frame> = srcs.iter().map(|s| &s.frame).collect();
        let t0 = std::time::Instant::now();
        let f = self.0.collage(&frames, &pieces, w, h);
        note("collage", t0);
        Some(f)
    }
}
