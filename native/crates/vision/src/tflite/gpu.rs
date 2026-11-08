//! The interpreter on the GPU (wgpu compute, kernels.wgsl): a model whose operators all have kernels (the selfie
//! segmenter's do) runs as one compute pass with every tensor on the card; only the input goes up and the outputs
//! come back. Buffers, weights (re-laid out once) and bind groups are made at load, so a run only records the
//! dispatches. Anything without a kernel is a load error, and the caller keeps the CPU interpreter.

use super::{Act, Model, Op, Result, strides};
use std::sync::Mutex;

const ENTRIES: [&str; 9] = ["conv", "depthwise", "binary", "transpose", "softmax", "sum", "resize", "tconv", "pointwise"];

struct Step {
    kernel: usize,
    bind: wgpu::BindGroup,
    groups: [u32; 2],
}

pub struct GpuModel {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipelines: Vec<wgpu::ComputePipeline>,
    steps: Vec<Step>,
    input: wgpu::Buffer,
    input_len: usize,
    outputs: Vec<(wgpu::Buffer, usize)>,
    readback: wgpu::Buffer,
    /// Runs one at a time (they share the buffers).
    lock: Mutex<()>,
    /// The adapter's name and backend.
    pub adapter: String,
}

fn act_code(a: Act) -> u32 {
    match a {
        Act::None => 0,
        Act::Relu => 1,
        Act::ReluN1To1 => 2,
        Act::Relu6 => 3,
        Act::Tanh => 4,
    }
}

/// Workgroups for `n` invocations of `size`, as (x, y) within the 65535 limit.
fn groups(n: usize, size: usize) -> [u32; 2] {
    let g = n.div_ceil(size).max(1);
    let x = g.min(65535);
    [x as u32, g.div_ceil(x) as u32]
}

fn bytes(v: &[f32]) -> &[u8] {
    // SAFETY: f32 has no padding or invalid bit patterns.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

impl GpuModel {
    /// Load `m` onto the first high-performance adapter. Err when there's no adapter or an operator has no kernel.
    pub fn new(m: &Model) -> Result<GpuModel> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU: {e}"))?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Err("only a software GPU".into());
        }
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("vision"),
            required_limits: wgpu::Limits { max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size, max_buffer_size: limits.max_buffer_size, ..Default::default() },
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("tflite"), source: wgpu::ShaderSource::Wgsl(include_str!("kernels.wgsl").into()) });
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tflite"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                storage(1, true),
                storage(2, true),
                storage(3, true),
                storage(4, false),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("tflite"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipelines = ENTRIES
            .iter()
            .map(|e| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(e), layout: Some(&pl), module: &module, entry_point: Some(e), compilation_options: Default::default(), cache: None })
            })
            .collect();
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let make = |len: usize| device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (len.max(4) * 4) as u64, usage, mapped_at_creation: false });
        let upload = |v: &[f32]| {
            let b = make(v.len());
            queue.write_buffer(&b, 0, bytes(v));
            b
        };
        let size = |i: usize| m.shapes[i].iter().product::<usize>();
        // Tensor buffers: by tensor id, shared where a reshape only renames one.
        let mut bufs: Vec<Option<wgpu::Buffer>> = vec![None; m.shapes.len()];
        let &input = m.inputs.first().ok_or("the model has no input")?;
        if m.inputs.len() != 1 {
            return Err("only one-input models run on the GPU".into());
        }
        bufs[input] = Some(make(size(input)));
        let dummy = make(4);
        let mut steps = vec![];
        for s in &m.steps {
            // Runtime inputs: computed tensors, or constants uploaded once.
            let mut ins = vec![];
            for &i in &s.inputs {
                if bufs[i].is_none() {
                    let c = m.consts[i].as_ref().ok_or_else(|| format!("{}: input not computed", m.names[s.output]))?;
                    bufs[i] = Some(upload(c));
                }
                ins.push(bufs[i].clone().unwrap());
            }
            if matches!(s.op, Op::Reshape) {
                bufs[s.output] = Some(ins[0].clone());
                continue;
            }
            let out = make(size(s.output));
            bufs[s.output] = Some(out.clone());
            let (xs, ys) = (&m.shapes[s.inputs[0]], &m.shapes[s.output]);
            let dim = |sh: &[usize], d: usize| sh.get(d).copied().unwrap_or(1) as u32;
            let (h, w, c) = (dim(xs, 1), dim(xs, 2), *xs.last().unwrap_or(&1) as u32);
            let (oh, ow) = (dim(ys, 1), dim(ys, 2));
            let n = size(s.output);
            let mut p = [0u32; 32];
            let (kernel, b, cc, g): (usize, Option<wgpu::Buffer>, Option<wgpu::Buffer>, [u32; 2]);
            // A dense or k×k convolution: weights padded to a multiple of four output channels.
            let conv = |wt: &[f32], bias: &[f32], kk: usize, cout: usize, ks: usize, stride: usize, pad: [usize; 2], a: Act, p: &mut [u32; 32]| {
                let c4 = cout.div_ceil(4) * 4;
                let mut wp = vec![0f32; kk * c4];
                for r in 0..kk {
                    wp[r * c4..r * c4 + cout].copy_from_slice(&wt[r * cout..(r + 1) * cout]);
                }
                let mut bp = vec![0f32; c4];
                bp[..cout].copy_from_slice(&bias[..cout]);
                p[..12].copy_from_slice(&[h, w, c, oh, ow, cout as u32, c4 as u32, ks as u32, stride as u32, pad[0] as u32, pad[1] as u32, act_code(a)]);
                (upload(&wp), upload(&bp), [((oh * ow) as usize).div_ceil(64) as u32, (cout.div_ceil(4)) as u32])
            };
            match &s.op {
                Op::Pointwise(l, a) => {
                    let (wb, bb, _) = conv(&l.wt, &l.b, l.inp, l.out, 1, 1, [0, 0], *a, &mut p);
                    // The tiled multiply: (oh·ow) is the pixel count however the shape is laid out.
                    let pixels = n / l.out.max(1);
                    p[3] = pixels as u32;
                    p[4] = 1;
                    (kernel, b, cc, g) = (8, Some(wb), Some(bb), [pixels.div_ceil(64) as u32, l.out.div_ceil(64) as u32]);
                }
                Op::Conv(cv, pad, a) => {
                    let (wb, bb, gg) = conv(&cv.wt, &cv.b, cv.ks * cv.ks * cv.inp, cv.out, cv.ks, cv.stride, *pad, *a, &mut p);
                    (kernel, b, cc, g) = (0, Some(wb), Some(bb), gg);
                }
                Op::Depthwise(d, pad, a) => {
                    p[..10].copy_from_slice(&[h, w, d.c as u32, oh, ow, d.ks as u32, d.stride as u32, pad[0] as u32, pad[1] as u32, act_code(*a)]);
                    (kernel, b, cc, g) = (1, Some(upload(&d.w)), Some(upload(&d.b)), groups(n, 256));
                }
                Op::Add(a) | Op::Mul(a) => {
                    let r = ys.len();
                    if r > 6 {
                        return Err("rank above 6".into());
                    }
                    let align = |sh: &[usize]| {
                        let mut v = vec![1usize; r - sh.len().min(r)];
                        v.extend_from_slice(sh);
                        let st = strides(&v);
                        v.iter().zip(st).map(|(&d, s)| if d == 1 { 0 } else { s as u32 }).collect::<Vec<_>>()
                    };
                    let (sa, sb) = (align(xs), align(&m.shapes[s.inputs[1]]));
                    p[0] = n as u32;
                    p[1] = r as u32;
                    p[2] = matches!(s.op, Op::Mul(_)) as u32;
                    p[3] = act_code(*a);
                    for d in 0..r {
                        (p[4 + d], p[10 + d], p[16 + d]) = (ys[d] as u32, sa[d], sb[d]);
                    }
                    (kernel, b, cc, g) = (2, Some(ins[1].clone()), None, groups(n, 256));
                }
                Op::Transpose(perm) => {
                    let r = ys.len();
                    let si = strides(xs);
                    p[0] = n as u32;
                    p[1] = r as u32;
                    for d in 0..r {
                        (p[4 + d], p[10 + d]) = (ys[d] as u32, si[perm[d]] as u32);
                    }
                    (kernel, b, cc, g) = (3, None, None, groups(n, 256));
                }
                Op::Softmax(beta) => {
                    let len = *xs.last().unwrap_or(&1);
                    p[..3].copy_from_slice(&[(n / len.max(1)) as u32, len as u32, beta.to_bits()]);
                    (kernel, b, cc, g) = (4, None, None, [((n / len.max(1)).div_ceil(64)) as u32, 1]);
                }
                Op::Sum(axes) => {
                    let r = xs.len();
                    let si = strides(xs);
                    let reduced: usize = axes.iter().map(|&a| xs[a]).product();
                    p[0] = n as u32;
                    p[1] = r as u32;
                    p[2] = reduced as u32;
                    for d in 0..r {
                        let red = axes.contains(&d);
                        (p[4 + d], p[10 + d], p[16 + d]) = (if red { 1 } else { xs[d] as u32 }, si[d] as u32, if red { xs[d] as u32 } else { 1 });
                    }
                    (kernel, b, cc, g) = (5, None, None, groups(n, 64));
                }
                Op::ResizeBilinear(al, half) | Op::ResizeNearest(al, half) => {
                    let scale = |i: u32, o: u32| if *al && o > 1 { (i - 1) as f32 / (o - 1) as f32 } else { i as f32 / o as f32 };
                    p[..10].copy_from_slice(&[h, w, c, oh, ow, *al as u32, *half as u32, matches!(s.op, Op::ResizeBilinear(..)) as u32, scale(h, oh).to_bits(), scale(w, ow).to_bits()]);
                    (kernel, b, cc, g) = (6, None, None, groups(n, 256));
                }
                Op::TransposeConv { wt, b: bias, k, stride, pad, act } => {
                    let cout = bias.len();
                    p[..13].copy_from_slice(&[h, w, c, oh, ow, cout as u32, k[0] as u32, k[1] as u32, stride[0] as u32, stride[1] as u32, pad[0] as u32, pad[1] as u32, act_code(*act)]);
                    (kernel, b, cc, g) = (7, Some(upload(wt)), Some(upload(bias)), groups(n, 256));
                }
                other => return Err(format!("{} has no GPU kernel", other.name())),
            }
            let ub = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 128, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            queue.write_buffer(&ub, 0, &p.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
            let (b, cc) = (b.unwrap_or_else(|| dummy.clone()), cc.unwrap_or_else(|| dummy.clone()));
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ub.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: ins[0].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: b.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: cc.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: out.as_entire_binding() },
                ],
            });
            steps.push(Step { kernel, bind, groups: g });
        }
        let mut outputs = vec![];
        for &o in &m.outputs {
            outputs.push((bufs[o].clone().ok_or("an output is not computed")?, size(o)));
        }
        let total: usize = outputs.iter().map(|o| o.1).sum();
        let readback = device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: (total.max(4) * 4) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        Ok(GpuModel { input: bufs[input].clone().unwrap(), input_len: size(input), device, queue, pipelines, steps, outputs, readback, lock: Mutex::new(()), adapter: format!("{} ({:?})", info.name, info.backend) })
    }

    /// Run on one input (NHWC); its outputs.
    pub fn run(&self, input: &[f32]) -> Result<Vec<Vec<f32>>> {
        if input.len() != self.input_len {
            return Err(format!("input: expected {} values", self.input_len));
        }
        let _g = self.lock.lock().unwrap();
        self.queue.write_buffer(&self.input, 0, bytes(input));
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for s in &self.steps {
                pass.set_pipeline(&self.pipelines[s.kernel]);
                pass.set_bind_group(0, &s.bind, &[]);
                pass.dispatch_workgroups(s.groups[0], s.groups[1], 1);
            }
        }
        let mut at = 0u64;
        for (b, len) in &self.outputs {
            enc.copy_buffer_to_buffer(b, 0, &self.readback, at, (*len * 4) as u64);
            at += (*len * 4) as u64;
        }
        self.queue.submit([enc.finish()]);
        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        let mut out = vec![];
        {
            let data = slice.get_mapped_range().map_err(|e| format!("{e:?}"))?;
            let mut at = 0;
            for (_, len) in &self.outputs {
                let b = &data[at * 4..(at + len) * 4];
                out.push(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect());
                at += len;
            }
        }
        self.readback.unmap();
        Ok(out)
    }
}