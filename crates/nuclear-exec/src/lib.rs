//! Execution of Nuclear modules on `c` channels: wasmtime, one thread per channel.
//!
//! ABI of a module instrumented by the forge (the one of spike 1, without imports):
//! - exports `memory`, `in_ptr() -> u32`, `out_ptr() -> u32`,
//!   `run(in_len: u32, a: u64, b: u64) -> u32` (length of the output),
//!   `fuse(left_len: u32, right_len: u32) -> u32` (inputs concatenated in the
//!   input buffer), and the mutable `i64` global `fuel`;
//! - canonical sequence, the same on every engine (otherwise the fuel consumed
//!   differs): `fuel = fuel_max`, call of `in_ptr` and `out_ptr`, copy of the
//!   input, then `fuel = fuel_max` again and call of `run` (or `fuse`);
//!   `fuel_used = fuel_max - fuel` after the call;
//! - `fuel` negative after a trap = `OutOfFuel`, otherwise `Trap`. Both are
//!   deterministic results, with an empty output.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use nuclear_core::{Hash32, INLINE_MAX, InlineOrRef, Nucleon, Outcome, hash};
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder, Val};

/// Cap of an output, as long as results travel inline (no blobs).
pub const OUTPUT_MAX: usize = 64 * 1024;
/// Cap of the input of a fusion: two outputs (design § 4.6). The fusion is not
/// a nucleon: its inputs do not travel, so the 4 KB limit of inline inputs does
/// not apply to it.
pub const FUSION_MAX: usize = 2 * OUTPUT_MAX;
/// Size of a WASM memory page.
const PAGE: usize = 64 * 1024;

#[derive(Debug)]
pub enum Error {
    /// The bytes received do not have the announced hash.
    HashModule,
    /// Module rejected by wasmtime (invalid, forbidden feature).
    Module(String),
    /// Input too big for the input buffer, or by reference.
    Input,
    /// Inputs of a fusion beyond two outputs.
    FusionInput,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::HashModule => write!(f, "wrong module hash"),
            Error::Module(e) => write!(f, "module rejected: {e}"),
            Error::Input => write!(f, "input out of bounds (inline, {INLINE_MAX} bytes at most)"),
            Error::FusionInput => write!(f, "fusion inputs out of bounds ({FUSION_MAX} bytes at most)"),
        }
    }
}

impl std::error::Error for Error {}

/// Result of an execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    pub outcome: Outcome,
    pub output: Vec<u8>,
    pub fuel_used: u64,
}

impl RunResult {
    pub fn verdict(&self) -> nuclear_core::Verdict {
        nuclear_core::Verdict { result_hash: hash(&self.output), outcome: self.outcome, fuel_used: self.fuel_used }
    }
}

/// Wasmtime engine shared by the channels, with the cache of compiled modules.
pub struct Runtime {
    engine: Engine,
    cache: Mutex<BTreeMap<Hash32, Module>>,
}

impl Runtime {
    pub fn new() -> Result<Self, Error> {
        let mut cfg = Config::new();
        // Determinism comes from the module (NaNs canonicalized by the forge), not from wasmtime.
        cfg.cranelift_nan_canonicalization(false);
        // Defense in depth: the forge already rejects these features (design § 3.1).
        // (threads: wasmtime feature not compiled in, so rejected outright.)
        cfg.wasm_relaxed_simd(false);
        cfg.wasm_simd(false);
        let engine = Engine::new(&cfg).map_err(|e| Error::Module(e.to_string()))?;
        Ok(Runtime { engine, cache: Mutex::new(BTreeMap::new()) })
    }

    /// Checks the hash of the module, compiles it once and keeps it in the cache.
    pub fn load(&self, module_id: &Hash32, bytes: &[u8]) -> Result<Module, Error> {
        if let Some(m) = self.cache.lock().unwrap().get(module_id) {
            return Ok(m.clone());
        }
        if &hash(bytes) != module_id {
            return Err(Error::HashModule);
        }
        let m = Module::new(&self.engine, bytes).map_err(|e| Error::Module(e.to_string()))?;
        if m.imports().len() != 0 {
            return Err(Error::Module("a module has no imports".into()));
        }
        self.cache.lock().unwrap().insert(*module_id, m.clone());
        Ok(m)
    }

    /// Executes a nucleon: `run(input, a, b)`.
    pub fn execute(&self, module: &Module, n: &Nucleon) -> Result<RunResult, Error> {
        let InlineOrRef::Inline(input) = &n.input else {
            return Err(Error::Input);
        };
        if input.len() > INLINE_MAX {
            return Err(Error::Input);
        }
        Ok(self.call(module, input, n.fuel_max, n.mem_max, Call::Run(n.a, n.b)))
    }

    /// Fuses two results: `fuse(left, right)`.
    pub fn fuse(
        &self,
        module: &Module,
        left: &[u8],
        right: &[u8],
        fuel_max: u64,
        mem_max: u32,
    ) -> Result<RunResult, Error> {
        if left.len() + right.len() > FUSION_MAX {
            return Err(Error::FusionInput);
        }
        let input = [left, right].concat();
        let call = Call::Fuse(left.len() as u32, right.len() as u32);
        Ok(self.call(module, &input, fuel_max, mem_max, call))
    }

    fn call(&self, module: &Module, input: &[u8], fuel_max: u64, mem_max: u32, call: Call) -> RunResult {
        let trap = RunResult { outcome: Outcome::Trap, output: Vec::new(), fuel_used: 0 };
        let limits = StoreLimitsBuilder::new()
            .memory_size((mem_max as usize).saturating_mul(PAGE))
            .instances(1)
            .memories(1)
            .tables(1)
            .table_elements(10_000)
            .build();
        let mut store = Store::new(&self.engine, limits);
        store.limiter(|l: &mut StoreLimits| l);
        let Ok(inst) = Instance::new(&mut store, module, &[]) else { return trap };
        let (Some(fuel), Some(mem)) = (inst.get_global(&mut store, "fuel"), inst.get_memory(&mut store, "memory"))
        else {
            return trap;
        };
        let fuel_max = fuel_max.min(i64::MAX as u64) as i64;
        let ptr = |store: &mut Store<StoreLimits>, name: &str| -> Option<usize> {
            let f = inst.get_typed_func::<(), u32>(&mut *store, name).ok()?;
            f.call(&mut *store, ()).ok().map(|p| p as usize)
        };
        // Canonical sequence (see the module header).
        if fuel.set(&mut store, Val::I64(fuel_max)).is_err() {
            return trap;
        }
        let (Some(in_ptr), Some(out_ptr)) = (ptr(&mut store, "in_ptr"), ptr(&mut store, "out_ptr")) else {
            return trap;
        };
        let Some(dst) = mem.data_mut(&mut store).get_mut(in_ptr..in_ptr + input.len()) else {
            return trap;
        };
        dst.copy_from_slice(input);
        let _ = fuel.set(&mut store, Val::I64(fuel_max));
        let r = match call {
            Call::Run(a, b) => inst
                .get_typed_func::<(u32, u64, u64), u32>(&mut store, "run")
                .and_then(|f| f.call(&mut store, (input.len() as u32, a, b))),
            Call::Fuse(l, d) => {
                inst.get_typed_func::<(u32, u32), u32>(&mut store, "fuse").and_then(|f| f.call(&mut store, (l, d)))
            }
        };
        let rest = fuel.get(&mut store).i64().unwrap_or(0);
        let fuel_used = fuel_max.wrapping_sub(rest) as u64;
        match r {
            Ok(n) if (n as usize) <= OUTPUT_MAX => match mem.data(&store).get(out_ptr..out_ptr + n as usize) {
                Some(s) => RunResult { outcome: Outcome::Ok, output: s.to_vec(), fuel_used },
                None => RunResult { fuel_used, ..trap },
            },
            Ok(_) => RunResult { fuel_used, ..trap },
            Err(_) if rest < 0 => RunResult { outcome: Outcome::OutOfFuel, output: Vec::new(), fuel_used },
            Err(_) => RunResult { fuel_used, ..trap },
        }
    }
}

enum Call {
    Run(u64, u64),
    Fuse(u32, u32),
}

/// A nucleon to execute; `tag` is returned as is with the result.
pub struct Work {
    pub tag: u64,
    pub module: Module,
    pub nucleon: Nucleon,
}

pub struct Done {
    pub tag: u64,
    pub nucleon: Nucleon,
    pub result: Result<RunResult, Error>,
}

/// `c` channels: `c` threads that pull work from a common queue.
/// A channel without work sleeps on the queue (no wakeup). Dropping `Channels`
/// closes the queue and ends the threads.
pub struct Channels {
    tx: Option<Sender<Work>>,
    pub completed: Receiver<Done>,
    threads: Vec<JoinHandle<()>>,
}

impl Channels {
    pub fn start(runtime: Arc<Runtime>, c: usize) -> Self {
        let (tx, queue) = mpsc::channel::<Work>();
        let (returned, completed) = mpsc::channel();
        let queue = Arc::new(Mutex::new(queue));
        let threads = (0..c.max(1))
            .map(|i| {
                let (runtime, queue, returned) = (runtime.clone(), queue.clone(), returned.clone());
                std::thread::Builder::new()
                    .name(format!("channel-{i}"))
                    .spawn(move || {
                        loop {
                            let t = match queue.lock().unwrap().recv() {
                                Ok(t) => t,
                                Err(_) => return,
                            };
                            let result = runtime.execute(&t.module, &t.nucleon);
                            let f = Done { tag: t.tag, nucleon: t.nucleon, result };
                            if returned.send(f).is_err() {
                                return;
                            }
                        }
                    })
                    .expect("channel thread")
            })
            .collect();
        Channels { tx: Some(tx), completed, threads }
    }

    pub fn submit(&self, t: Work) {
        // The threads only stop when the queue is closed: the send succeeds.
        let _ = self.tx.as_ref().expect("channels open").send(t);
    }
}

impl Drop for Channels {
    fn drop(&mut self) {
        self.tx = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
