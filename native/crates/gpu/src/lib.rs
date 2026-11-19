//! The GPU (L2): the effect kernels TypeScript runs in WebGL (RGB split, Slices, Mirror, Crush, Noise, Wave,
//! Transform, Datamosh), track blending and the dissolve/wipe transition, as wgpu compute shaders. It implements
//! `engine::gpu::Gpu`, so the chain runner keeps runs of these effects on the card. Each effect's random numbers
//! are drawn on the CPU from its own RNG in the CPU effect's order, so seeds behave the same.

pub mod video;

use engine::effect::Ctx;
use engine::effects::pixel::mosh_field;
use engine::gpu::{Gpu, GpuImage};
use engine::params::Params;
use engine::util::js_round;
use engine::Frame;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

const KERNELS: [&str; 10] = ["rgb", "slices", "mirror", "crush", "noise", "wave", "transform", "datamosh", "blend", "mix"];
/// The effects with kernels.
pub const EFFECTS: [&str; 8] = ["rgb", "slices", "mirror", "crush", "noise", "wave", "transform", "datamosh"];

pub struct WgpuGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipelines: HashMap<&'static str, wgpu::ComputePipeline>,
    sampler: wgpu::Sampler,
    dummy: wgpu::Texture,
    images: RefCell<HashMap<u64, wgpu::Texture>>,
    next: Cell<u64>,
    /// The adapter's name and backend.
    pub adapter: String,
}

fn source() -> String {
    let mut s = include_str!("kernels.wgsl").to_string();
    for k in KERNELS {
        s += &format!(
            "\n@compute @workgroup_size(8, 8) fn e_{k}(@builtin(global_invocation_id) g: vec3<u32>) {{\n  let s = size();\n  if (i32(g.x) >= s.x || i32(g.y) >= s.y) {{ return; }}\n  let p = vec2<i32>(g.xy);\n  textureStore(dst, p, k_{k}(p));\n}}\n"
        );
    }
    s
}

impl WgpuGpu {
    /// A GPU device, or None where there is none (the engine then runs everything on the CPU).
    pub fn new() -> Option<WgpuGpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .ok()?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("effects"), ..Default::default() })).ok()?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("kernels"), source: wgpu::ShaderSource::Wgsl(source().into()) });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kernels"),
            entries: &[
                tex(0),
                entry(1, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba8Unorm, view_dimension: wgpu::TextureViewDimension::D2 }),
                entry(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(3, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
                tex(4),
                entry(5, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("kernels"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipelines = KERNELS
            .iter()
            .map(|k| {
                let entry = format!("e_{k}");
                let p = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(k),
                    layout: Some(&pl),
                    module: &module,
                    entry_point: Some(&entry),
                    compilation_options: Default::default(),
                    cache: None,
                });
                (*k, p)
            })
            .collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let dummy = Self::make_texture(&device, 1, 1);
        Some(WgpuGpu {
            device,
            queue,
            layout,
            pipelines,
            sampler,
            dummy,
            images: RefCell::new(HashMap::new()),
            next: Cell::new(1),
            adapter: format!("{} ({:?})", info.name, info.backend),
        })
    }

    fn make_texture(device: &wgpu::Device, w: usize, h: usize) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn put(&self, t: wgpu::Texture, w: usize, h: usize) -> GpuImage {
        let id = self.next.get();
        self.next.set(id + 1);
        self.images.borrow_mut().insert(id, t);
        GpuImage { id, width: w, height: h }
    }

    fn write(&self, t: &wgpu::Texture, f: &Frame) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &f.data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(f.width as u32 * 4), rows_per_image: Some(f.height as u32) },
            wgpu::Extent3d { width: f.width as u32, height: f.height as u32, depth_or_array_layers: 1 },
        );
    }

    fn read(&self, t: &wgpu::Texture, w: usize, h: usize) -> Frame {
        let row = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: Some(h as u32) } },
            wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let mut out = vec![0u8; w * h * 4];
        if rx.recv().ok().and_then(|r| r.ok()).is_some() {
            if let Ok(data) = slice.get_mapped_range() {
                for y in 0..h {
                    out[y * w * 4..(y + 1) * w * 4].copy_from_slice(&data[y * row..y * row + w * 4]);
                }
            }
        }
        Frame::from_data(w, h, out)
    }

    /// Run one kernel over `src` (and `src1`) into a new texture of the same size.
    fn dispatch(&self, kernel: &str, src: &wgpu::Texture, src1: Option<&wgpu::Texture>, uniforms: &[f32], data: &[[f32; 4]]) -> wgpu::Texture {
        let (w, h) = (src.width() as usize, src.height() as usize);
        let out = Self::make_texture(&self.device, w, h);
        let mut u = [0f32; 16];
        u[..uniforms.len()].copy_from_slice(uniforms);
        let ub = self.buffer(bytes(&u), wgpu::BufferUsages::UNIFORM);
        let flat: Vec<f32> = if data.is_empty() { vec![0.0; 4] } else { data.iter().flatten().copied().collect() };
        let db = self.buffer(bytes(&flat), wgpu::BufferUsages::STORAGE);
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (v0, v1, vo) = (view(src), view(src1.unwrap_or(&self.dummy)), view(&out));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(kernel),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&v0) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&vo) },
                wgpu::BindGroupEntry { binding: 2, resource: ub.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: db.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&v1) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipelines[kernel]);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups((w as u32).div_ceil(8), (h as u32).div_ceil(8), 1);
        }
        self.queue.submit([enc.finish()]);
        out
    }

    fn buffer(&self, contents: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: contents.len() as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&b, 0, contents);
        b
    }

    fn texture_of(&self, f: &Frame) -> wgpu::Texture {
        let t = Self::make_texture(&self.device, f.width, f.height);
        self.write(&t, f);
        t
    }
}

fn bytes(v: &[f32]) -> &[u8] {
    bytemuck::cast_slice(v)
}

const MIRROR_MODES: [&str; 6] = ["left → right", "right → left", "top → bottom", "bottom → top", "quad", "kaleido"];
const BLEND_MODES: [&str; 10] = ["normal", "screen", "multiply", "difference", "exclusion", "overlay", "hard-light", "lighter", "hue", "color-dodge"];

impl Gpu for WgpuGpu {
    fn supports(&self, kind: &str) -> bool {
        EFFECTS.contains(&kind)
    }
    fn needs_input(&self, kind: &str) -> bool {
        kind == "datamosh"
    }
    fn upload(&self, f: &Frame) -> GpuImage {
        let t = self.texture_of(f);
        self.put(t, f.width, f.height)
    }
    fn download(&self, img: &GpuImage) -> Frame {
        let images = self.images.borrow();
        self.read(&images[&img.id], img.width, img.height)
    }
    fn release(&self, img: GpuImage) {
        self.images.borrow_mut().remove(&img.id);
    }

    fn apply(&self, img: &GpuImage, kind: &str, p: &Params, c: &mut Ctx, input: Option<&Frame>) -> GpuImage {
        let (w, h) = (img.width as f64, img.height as f64);
        let k = c.k;
        let mut data: Vec<[f32; 4]> = Vec::new();
        let mut passes = 1;
        let uniforms: Vec<f32> = match kind {
            "rgb" => ["rx", "ry", "bx", "by"].iter().map(|key| js_round(p.num(key) * k) as f32).collect(),
            "slices" => {
                // The bands, drawn with the CPU's RNG in the same order as the CPU effect.
                let (max_h, max_s) = ((p.num("height") * k).max(1.0), p.num("shift") * k);
                data = vec![[0.0; 4]; img.height];
                let mut y = 0usize;
                while y < img.height {
                    let bh = js_round((0.15 + c.rng() * 0.85) * max_h).max(1.0) as usize;
                    let hit = c.rng() < p.num("prob");
                    let sh = js_round((c.rng() * 2.0 - 1.0) * max_s);
                    for row in data.iter_mut().take((y + bh).min(img.height)).skip(y) {
                        *row = [if hit { 1.0 } else { 0.0 }, sh as f32, y as f32, 0.0];
                    }
                    y += bh;
                }
                vec![["shift", "rgb split", "smear"].iter().position(|m| p.is("mode", m)).map_or(-1.0, |i| i as f32)]
            }
            "mirror" => vec![
                MIRROR_MODES.iter().position(|m| p.is("mode", m)).map_or(-1.0, |i| i as f32),
                p.num("seg") as f32,
                p.num("rot").to_radians() as f32,
                p.num("zoom") as f32,
            ],
            "crush" => vec![js_round(p.num("block") * k).max(1.0) as f32, p.num("levels") as f32, if p.bool("mono") { 1.0 } else { 0.0 }],
            "noise" => vec![
                p.num("grain") as f32,
                p.num("scan") as f32,
                js_round(p.num("spacing") * k).max(2.0) as f32,
                if p.bool("mono") { 1.0 } else { 0.0 },
                (c.rng() * 16777216.0).floor() as f32,
            ],
            "wave" => vec![
                (p.num("amount") * k) as f32,
                (p.num("size") * k).max(1.0) as f32,
                (p.num("phase") * 2.0 * std::f64::consts::PI) as f32,
                if p.is("dir", "vertical") { 1.0 } else { 0.0 },
            ],
            "transform" => vec![
                (p.num("x") * w) as f32,
                (p.num("y") * h) as f32,
                p.num("zoom") as f32,
                p.num("rot").to_radians() as f32,
                if p.is("edge", "clear") { 1.0 } else { 0.0 },
            ],
            "datamosh" => {
                let blank;
                let input = match input {
                    Some(f) => f,
                    None => {
                        blank = Frame::new(img.width, img.height);
                        &blank
                    }
                };
                let m = mosh_field(input, p, k, &mut c.rng, c.sources);
                data = (0..m.bw * m.bh).map(|i| [m.vx[i] as f32, m.vy[i] as f32, m.act[i] as f32, 0.0]).collect();
                passes = js_round(p.num("frames")).max(1.0) as usize;
                vec![m.b as f32, m.bw as f32]
            }
            _ => vec![],
        };
        let images = self.images.borrow();
        let mut cur = self.dispatch(kind, &images[&img.id], None, &uniforms, &data);
        drop(images);
        for _ in 1..passes {
            cur = self.dispatch(kind, &cur, None, &uniforms, &data);
        }
        self.put(cur, img.width, img.height)
    }

    fn composite(&self, acc: &Frame, layer: &Frame, blend: &str, opacity: f64) -> Option<Frame> {
        let mode = BLEND_MODES.iter().position(|m| *m == blend).unwrap_or(0) as f32;
        let (b, l) = (self.texture_of(acc), self.texture_of(layer));
        let out = self.dispatch("blend", &l, Some(&b), &[mode, opacity.clamp(0.0, 1.0) as f32], &[]);
        Some(self.read(&out, layer.width, layer.height))
    }

    fn transition_mix(&self, a: &Frame, b: &Frame, wipe: bool, t: f64, dir: usize, soft: f64) -> Option<Frame> {
        let (ta, tb) = (self.texture_of(a), self.texture_of(b));
        let out = self.dispatch("mix", &tb, Some(&ta), &[t as f32, if wipe { 1.0 } else { 0.0 }, dir as f32, soft as f32], &[]);
        Some(self.read(&out, b.width, b.height))
    }
}
