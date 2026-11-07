//! Planar 8-bit 4:2:0 to RGBA on the GPU: three R8 textures in, one RGBA8 texture out, drawn by one
//! full-screen triangle. The output texture is what egui shows, registered once as a native texture.

use eframe::wgpu;
use filmcraft_h264::Picture;

const SHADER: &str = r#"
struct Out { @builtin(position) pos: vec4<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
  var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
  var o: Out; o.pos = vec4(p[i], 0.0, 1.0); return o;
}
@group(0) @binding(0) var ty: texture_2d<f32>;
@group(0) @binding(1) var tu: texture_2d<f32>;
@group(0) @binding(2) var tv: texture_2d<f32>;
struct Params { m0: vec4<f32>, m1: vec4<f32>, m2: vec4<f32>, range: vec4<f32> };
@group(0) @binding(3) var<uniform> k: Params;
@fragment fn fs(in: Out) -> @location(0) vec4<f32> {
  let p = vec2<i32>(in.pos.xy);
  let y = textureLoad(ty, p, 0).r;
  let u = textureLoad(tu, p / 2, 0).r;
  let v = textureLoad(tv, p / 2, 0).r;
  // range.x/y: luma offset and scale; range.z: chroma scale (limited or full range).
  let yuv = vec3((y - k.range.x) * k.range.y, (u - 0.5) * k.range.z, (v - 0.5) * k.range.z);
  let rgb = vec3(dot(k.m0.xyz, yuv), dot(k.m1.xyz, yuv), dot(k.m2.xyz, yuv));
  return vec4(clamp(rgb, vec3(0.0), vec3(1.0)), 1.0);
}
"#;

pub struct Yuv {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    planes: Option<Planes>,
}

struct Planes {
    size: (u32, u32),
    y: wgpu::Texture,
    u: wgpu::Texture,
    v: wgpu::Texture,
    pub out: wgpu::Texture,
    bind: wgpu::BindGroup,
}

impl Yuv {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("yuv"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("yuv"),
            entries: &[
                tex(0),
                tex(1),
                tex(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("yuv"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("yuv"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor { label: Some("yuv"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self { pipeline, layout, params, planes: None }
    }

    /// Upload a picture and convert it. Returns the output texture's view when the texture was (re)made,
    /// so the caller can register it with egui once.
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pic: &Picture) -> Option<wgpu::TextureView> {
        let size = (pic.width, pic.height);
        let mut made = None;
        if self.planes.as_ref().map(|p| p.size) != Some(size) {
            let plane = |w, h, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: if usage == 0 { wgpu::TextureFormat::R8Unorm } else { wgpu::TextureFormat::Rgba8Unorm },
                    usage: if usage == 0 {
                        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST
                    } else {
                        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC
                    },
                    view_formats: &[],
                })
            };
            let (cw, ch) = (pic.chroma_width, pic.chroma_height);
            let (y, u, v, out) = (plane(size.0, size.1, 0), plane(cw, ch, 0), plane(cw, ch, 0), plane(size.0, size.1, 1));
            let view = |t: &wgpu::Texture| t.create_view(&Default::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("yuv"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view(&y)) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view(&u)) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&view(&v)) },
                    wgpu::BindGroupEntry { binding: 3, resource: self.params.as_entire_binding() },
                ],
            });
            made = Some(view(&out));
            self.planes = Some(Planes { size, y, u, v, out, bind });
        }
        let p = self.planes.as_ref()?;
        let upload = |t: &wgpu::Texture, data: &[u8], stride: usize, w: u32, h: u32| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride as u32), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        };
        upload(&p.y, &pic.y, pic.y_stride, pic.width, pic.height);
        upload(&p.u, &pic.u, pic.uv_stride, pic.chroma_width, pic.chroma_height);
        upload(&p.v, &pic.v, pic.uv_stride, pic.chroma_width, pic.chroma_height);
        queue.write_buffer(&self.params, 0, &params(pic));
        let view = p.out.create_view(&Default::default());
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("yuv"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &p.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
        made
    }
}

impl Yuv {
    /// Read the last converted frame back from the GPU as RGBA (to check the GPU path against the CPU one).
    pub fn read_back(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<(u32, u32, Vec<u8>)> {
        let p = self.planes.as_ref()?;
        let (w, h) = p.size;
        let row = (w * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &p.out, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().ok()?.ok()?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            out.extend_from_slice(&data[y * row as usize..y * row as usize + w as usize * 4]);
        }
        Some((w, h, out))
    }
}

/// The matrix and range for a picture: BT.709 unless it says BT.601; limited range unless full.
fn params(pic: &Picture) -> [u8; 64] {
    let (kr, kb) = if matches!(pic.color.matrix, 5 | 6) { (0.299f32, 0.114f32) } else { (0.2126, 0.0722) };
    let kg = 1.0 - kr - kb;
    let m = [
        [1.0, 0.0, 2.0 - 2.0 * kr, 0.0],
        [1.0, -(2.0 - 2.0 * kb) * kb / kg, -(2.0 - 2.0 * kr) * kr / kg, 0.0],
        [1.0, 2.0 - 2.0 * kb, 0.0, 0.0],
    ];
    let range: [f32; 4] = if pic.color.full_range { [0.0, 1.0, 1.0, 0.0] } else { [16.0 / 255.0, 255.0 / 219.0, 255.0 / 224.0, 0.0] };
    let mut out = [0u8; 64];
    let all: Vec<f32> = m.iter().flatten().copied().chain(range).collect();
    for (i, f) in all.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
    }
    out
}

/// The same conversion on the CPU (for PNG snapshots from the headless test).
pub fn to_rgb(pic: &Picture) -> Vec<u8> {
    let k: Vec<f32> = params(pic).chunks(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let (w, h) = (pic.width as usize, pic.height as usize);
    let mut out = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let yy = (pic.y[y * pic.y_stride + x] as f32 / 255.0 - k[12]) * k[13];
            let u = (pic.u[(y / 2) * pic.uv_stride + x / 2] as f32 / 255.0 - 0.5) * k[14];
            let v = (pic.v[(y / 2) * pic.uv_stride + x / 2] as f32 / 255.0 - 0.5) * k[14];
            for c in 0..3 {
                let r = k[c * 4] * yy + k[c * 4 + 1] * u + k[c * 4 + 2] * v;
                out[(y * w + x) * 3 + c] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    out
}
