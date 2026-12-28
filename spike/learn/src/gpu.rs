//! Scores of a whole generation on the card. The text and the tables stay on the card; each generation sends
//! the base weights (24 KB) and a few numbers, and reads back one integer per variant.
use crate::model::{NW, Tables};
use wgpu::BufferUsages as U;

const COMMON: &str = include_str!("../shaders/common.wgsl");
const PERTURB: &str = include_str!("../shaders/perturb.wgsl");
const EVAL: &str = include_str!("../shaders/eval.wgsl");
/// Variants built at once on the card: 2048 x 24 KB = 49 MB, under the 128 MB WebGPU guarantees per buffer.
pub const CHUNK: usize = 2048;

fn bytes(v: &[u32]) -> &[u8] {
    // SAFETY: u32 has no padding, u8 has no alignment requirement, the length covers the slice.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 4) }
}

pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

pub struct Gpu {
    pub name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    perturb: wgpu::ComputePipeline,
    eval: wgpu::ComputePipeline,
    base: wgpu::Buffer,
    params: Vec<wgpu::Buffer>,
    scores: wgpu::Buffer,
    back: wgpu::Buffer,
    groups: Vec<(wgpu::BindGroup, wgpu::BindGroup)>,
    len: u32,
    chunks: usize,
}

impl Gpu {
    /// First adapter of the machine, or the one whose name contains `want`.
    pub fn new(text: &[u8], tables: &Tables, variants: usize, want: Option<&str>) -> Option<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapters = block_on(instance.enumerate_adapters(wgpu::Backends::all()));
        let adapter = adapters.into_iter().find(|a| want.is_none_or(|w| a.get_info().name.contains(w)))?;
        let info = adapter.get_info();
        let name = format!("{} | {:?} | {:?}", info.name, info.backend, info.device_type);
        let limits = wgpu::Limits { max_storage_buffer_binding_size: 128 << 20, max_buffer_size: 128 << 20, ..Default::default() };
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() })).ok()?;
        let d = &device;
        let pipeline = |src: &str| {
            let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{src}").into()),
            });
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (perturb, eval) = (pipeline(PERTURB), pipeline(EVAL));
        let buffer = |size: usize, usage| {
            d.create_buffer(&wgpu::BufferDescriptor { label: None, size: size as u64, usage, mapped_at_creation: false })
        };
        let chunk = variants.min(CHUNK);
        let chunks = variants.div_ceil(CHUNK);
        let mut words = vec![0u32; text.len().div_ceil(4)];
        for (i, &c) in text.iter().enumerate() {
            words[i / 4] |= (c as u32) << (8 * (i % 4));
        }
        let btext = buffer(words.len() * 4, U::STORAGE | U::COPY_DST);
        queue.write_buffer(&btext, 0, bytes(&words));
        let tab: Vec<u32> = tables.exp.iter().chain(&tables.ln).copied().collect();
        let btables = buffer(tab.len() * 4, U::STORAGE | U::COPY_DST);
        queue.write_buffer(&btables, 0, bytes(&tab));
        let base = buffer(NW * 4, U::STORAGE | U::COPY_DST);
        let bvariants = buffer(chunk * NW * 4, U::STORAGE);
        let scores = buffer(variants * 4, U::STORAGE | U::COPY_DST | U::COPY_SRC);
        let back = buffer(variants * 4, U::MAP_READ | U::COPY_DST);
        // One uniform buffer per chunk: several writes to one buffer before a single submit would keep the last.
        let params: Vec<_> = (0..chunks).map(|_| buffer(32, U::UNIFORM | U::COPY_DST)).collect();
        let bind = |p: &wgpu::ComputePipeline, list: &[&wgpu::Buffer], scores_at: Option<usize>| {
            let entries: Vec<_> = list
                .iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: match scores_at {
                        Some(at) if i == 3 => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: b,
                            offset: (at * 4) as u64,
                            size: None,
                        }),
                        _ => b.as_entire_binding(),
                    },
                })
                .collect();
            d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries: &entries })
        };
        let groups = (0..chunks)
            .map(|c| {
                (
                    bind(&perturb, &[&base, &bvariants, &params[c]], None),
                    bind(&eval, &[&bvariants, &btext, &btables, &scores, &params[c]], Some(c * CHUNK)),
                )
            })
            .collect();
        Some(Gpu { name, device, queue, perturb, eval, base, params, scores, back, groups, len: text.len() as u32, chunks })
    }

    /// Loss of each variant, exactly as `model::score` computes it on the CPU.
    pub fn scores(&self, base: &[u32], round: u32, variants: usize, sigma: i32, batch: u32) -> Vec<i32> {
        self.queue.write_buffer(&self.base, 0, bytes(base));
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.scores, 0, Some((variants * 4) as u64));
        for c in 0..self.chunks {
            let first = c * CHUNK;
            let count = (variants - first).min(CHUNK) as u32;
            let p = [round, sigma as u32, first as u32, batch, self.len, count, 0, 0];
            self.queue.write_buffer(&self.params[c], 0, bytes(&p));
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.perturb);
            pass.set_bind_group(0, &self.groups[c].0, &[]);
            pass.dispatch_workgroups(NW.div_ceil(64) as u32, count, 1);
            pass.set_pipeline(&self.eval);
            pass.set_bind_group(0, &self.groups[c].1, &[]);
            pass.dispatch_workgroups(batch.div_ceil(64), count, 1);
        }
        enc.copy_buffer_to_buffer(&self.scores, 0, &self.back, 0, (variants * 4) as u64);
        self.queue.submit([enc.finish()]);
        self.back.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("read back"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let out = self.back.slice(..).get_mapped_range().expect("mapped range")[..variants * 4]
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        self.back.unmap();
        out
    }
}
