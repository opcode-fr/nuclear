//! GPU trial: does the same WGSL program give the same result everywhere, and is it worth it?
//! Throwaway code. Report: docs/spike-3.md.
use std::time::Instant;

const MATMUL: &str = include_str!("../shaders/matmul.wgsl");
const MIX: &str = include_str!("../shaders/mix.wgsl");
const SIZES: [usize; 3] = [512, 1024, 2048];
const MIX_LEN: usize = 1 << 18;
const MIX_ROUNDS: u32 = 2048;

fn runs() -> usize {
    std::env::var("RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(5)
}

/// Same generator as web/page.js.
fn word(i: usize, seed: u32) -> u32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B9) ^ seed;
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    x ^ (x >> 16)
}
fn words(n: usize, seed: u32) -> Vec<u32> {
    (0..n).map(|i| word(i, seed)).collect()
}
/// Exact f32 in [-1, 1), carried as bits.
fn floats(n: usize, seed: u32) -> Vec<u32> {
    (0..n).map(|i| ((word(i, seed) >> 8) as f32 / 8_388_608.0 - 1.0).to_bits()).collect()
}

/// Two FNV-1a passes over 32-bit words: enough to compare honest results, not a security hash.
fn hash(v: &[u32]) -> String {
    let (mut h, mut g) = (0x811C_9DC5u32, 0x1234_5678u32);
    for &x in v {
        h = (h ^ x).wrapping_mul(0x0100_0193);
        h ^= h >> 15;
        g = (g ^ x).wrapping_mul(0x85EB_CA6B);
        g ^= g >> 13;
    }
    format!("{h:08x}{g:08x}")
}

fn median(mut t: Vec<f64>) -> f64 {
    t.sort_by(f64::total_cmp);
    t[t.len() / 2]
}

/// CPU reference on every core. Blocks of 64 k keep B in cache without changing the order of sums.
fn cpu_matmul<T: Copy + Send + Sync>(
    n: usize, a: &[u32], b: &[u32], threads: usize, get: fn(u32) -> T, put: fn(T) -> u32,
    step: impl Fn(T, T, T) -> T + Sync,
) -> Vec<u32> {
    let a: Vec<T> = a.iter().map(|&x| get(x)).collect();
    let b: Vec<T> = b.iter().map(|&x| get(x)).collect();
    let mut out = vec![get(0); n * n];
    let rows = n.div_ceil(threads);
    std::thread::scope(|s| {
        for (t, part) in out.chunks_mut(rows * n).enumerate() {
            let (a, b, step) = (&a, &b, &step);
            s.spawn(move || {
                for kb in (0..n).step_by(64) {
                    for (r, line) in part.chunks_mut(n).enumerate() {
                        let i = t * rows + r;
                        for k in kb..(kb + 64).min(n) {
                            let x = a[i * n + k];
                            for (o, &y) in line.iter_mut().zip(&b[k * n..(k + 1) * n]) {
                                *o = step(*o, x, y);
                            }
                        }
                    }
                }
            });
        }
    });
    out.into_iter().map(put).collect()
}

fn mix(mut x: u32, y: u32) -> u32 {
    for r in 0..MIX_ROUNDS {
        x = x.wrapping_mul(1_664_525).wrapping_add(y);
        x ^= x >> (r & 31);
        x = x.wrapping_add(x / ((y & 1023) + 1)).wrapping_add(x % ((y >> 20) + 1));
        let s = x as i32;
        x = (s >> 3).wrapping_sub((s / 7).wrapping_mul(5)).wrapping_add(s % 13) as u32;
        x = x.rotate_left(5);
    }
    x
}
fn cpu_mix(a: &[u32], b: &[u32], threads: usize) -> Vec<u32> {
    let mut out = vec![0; a.len()];
    let part = a.len().div_ceil(threads);
    std::thread::scope(|s| {
        for (t, o) in out.chunks_mut(part).enumerate() {
            s.spawn(move || {
                for (i, v) in o.iter_mut().enumerate() {
                    *v = mix(a[t * part + i], b[t * part + i]);
                }
            });
        }
    });
    out
}

/// Distance in representable f32 values.
fn ulp(a: u32, b: u32) -> u64 {
    let key = |x: u32| if x >> 31 == 1 { -((x & 0x7FFF_FFFF) as i64) } else { x as i64 };
    key(a).abs_diff(key(b))
}

fn bytes(v: &[u32]) -> &[u8] {
    // SAFETY: u32 has no padding, u8 has no alignment requirement, the length covers the slice.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 4) }
}

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    /// Median time from sending the inputs to holding the result, transfers included.
    fn run(&self, src: &str, a: &[u32], b: &[u32], params: [u32; 4], groups: [u32; 2], runs: usize) -> (Vec<u32>, f64) {
        use wgpu::BufferUsages as U;
        let d = &self.device;
        let size = (a.len() * 4) as u64;
        let buffer = |size, usage| {
            d.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
        };
        let ba = buffer(size, U::STORAGE | U::COPY_DST);
        let bb = buffer(size, U::STORAGE | U::COPY_DST);
        let bo = buffer(size, U::STORAGE | U::COPY_SRC);
        let bp = buffer(16, U::UNIFORM | U::COPY_DST);
        let back = buffer(size, U::MAP_READ | U::COPY_DST);
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let entry = |binding, b: &wgpu::Buffer| (binding, b.clone());
        let list = [entry(0, &ba), entry(1, &bb), entry(2, &bo), entry(3, &bp)];
        let entries: Vec<_> = list
            .iter()
            .map(|(binding, b)| wgpu::BindGroupEntry { binding: *binding, resource: b.as_entire_binding() })
            .collect();
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        self.queue.write_buffer(&bp, 0, bytes(&params));
        let (mut out, mut times) = (vec![], vec![]);
        for i in 0..=runs {
            let t = Instant::now();
            self.queue.write_buffer(&ba, 0, bytes(a));
            self.queue.write_buffer(&bb, 0, bytes(b));
            let mut enc = d.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(groups[0], groups[1], 1);
            }
            enc.copy_buffer_to_buffer(&bo, 0, &back, 0, size);
            self.queue.submit([enc.finish()]);
            back.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("read back"));
            d.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            out = back
                .slice(..)
                .get_mapped_range()
                .expect("mapped range")
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            back.unmap();
            // The first run pays for warming up: not counted.
            if i > 0 {
                times.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        (out, median(times))
    }
}

struct Case {
    name: String,
    float: bool,
    src: String,
    a: Vec<u32>,
    b: Vec<u32>,
    params: [u32; 4],
    groups: [u32; 2],
    reference: Vec<u32>,
    cpu_ms: f64,
}

fn timed(runs: usize, f: impl Fn() -> Vec<u32>) -> (Vec<u32>, f64) {
    let mut out = f();
    let times = (0..runs)
        .map(|_| {
            let t = Instant::now();
            out = f();
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    (out, median(times))
}

fn main() {
    let runs = runs();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut cases = vec![];
    for float in [false, true] {
        for n in SIZES {
            let make = if float { floats } else { words };
            let (a, b) = (make(n * n, 1), make(n * n, 2));
            let (reference, cpu_ms) = timed(runs, || {
                if float {
                    cpu_matmul(n, &a, &b, threads, f32::from_bits, f32::to_bits, |o, x, y| o + x * y)
                } else {
                    cpu_matmul(n, &a, &b, threads, |x| x, |x| x, |o, x, y| o.wrapping_add(x.wrapping_mul(y)))
                }
            });
            let ty = if float { "f32" } else { "u32" };
            cases.push(Case {
                name: format!("matmul-{ty}-{n}"),
                float,
                src: MATMUL.replace("__T__", ty),
                a,
                b,
                params: [n as u32, n as u32 / 4, 0, 0],
                groups: [(n / 4).div_ceil(8) as u32, n.div_ceil(8) as u32],
                reference,
                cpu_ms,
            });
        }
    }
    let (a, b) = (words(MIX_LEN, 3), words(MIX_LEN, 4));
    let (reference, cpu_ms) = timed(runs, || cpu_mix(&a, &b, threads));
    cases.push(Case {
        name: "mix-u32".into(),
        float: false,
        src: MIX.into(),
        a,
        b,
        params: [MIX_LEN as u32, MIX_ROUNDS, 0, 0],
        groups: [MIX_LEN.div_ceil(64) as u32, 1],
        reference,
        cpu_ms,
    });

    println!("# native, {} {}, {threads} threads, median of {runs}", std::env::consts::OS, std::env::consts::ARCH);
    for c in &cases {
        println!("CPU | {} | {} | {:.1} ms", c.name, hash(&c.reference), c.cpu_ms);
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapters = block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    if adapters.is_empty() {
        println!("no GPU found");
        std::process::exit(2);
    }
    let mut wrong = 0;
    for adapter in adapters {
        let info = adapter.get_info();
        println!("\n## {} | {:?} | {:?} | {} {}", info.name, info.backend, info.device_type, info.driver, info.driver_info);
        let Ok((device, queue)) = block_on(adapter.request_device(&Default::default())) else {
            println!("device refused");
            continue;
        };
        let gpu = Gpu { device, queue };
        for c in &cases {
            let (out, ms) = gpu.run(&c.src, &c.a, &c.b, c.params, c.groups, runs);
            let differ = out.iter().zip(&c.reference).filter(|(x, y)| x != y).count();
            let verdict = if c.float {
                let ulps = out.iter().zip(&c.reference).map(|(&x, &y)| ulp(x, y)).max().unwrap_or(0);
                let abs = out.iter().zip(&c.reference)
                    .map(|(&x, &y)| (f32::from_bits(x) - f32::from_bits(y)).abs())
                    .fold(0f32, f32::max);
                format!("{differ}/{} differ, max {ulps} ulp, max abs {abs:.2e}", out.len())
            } else {
                wrong += usize::from(differ > 0);
                if differ == 0 { "identical".into() } else { format!("DIFFERENT ({differ})") }
            };
            println!("GPU | {} | {} | {ms:.1} ms | x{:.1} vs CPU | {verdict}", c.name, hash(&out), c.cpu_ms / ms);
        }
    }
    if wrong > 0 {
        println!("\nFAIL: {wrong} integer results differ");
        std::process::exit(1);
    }
    println!("\nintegers identical on every GPU of this machine");
}
