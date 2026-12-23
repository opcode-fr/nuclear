//! Runner of the spike (throwaway).
//!   spike-runner native <a> <b> [reps]
//!   spike-runner wasm <module.wasm> <a> <b> [fuel] [reps]
//!   spike-runner pion            (stdin: "outcome fuel_left hex" lines)
//! Output: one JSON line per execution. The pion hash covers
//! outcome (u8) || fuel_left (i64 LE) || output.

use std::io::BufRead;
use std::time::Instant;
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder, Val};

fn pion_hash(outcome: u8, fuel_left: i64, out: &[u8]) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&[outcome]);
    h.update(&fuel_left.to_le_bytes());
    h.update(out);
    h.finalize().to_hex().to_string()
}

fn cpu_secs() -> f64 {
    // CPU time of the process (user + system), Linux
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let f: Vec<&str> = s.rsplit(')').next().unwrap().split_whitespace().collect();
    let tck = 100.0; // CLK_TCK on Linux
    (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / tck
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args[1].as_str() {
        "native" => {
            let (a, b): (u64, u64) = (args[2].parse().unwrap(), args[3].parse().unwrap());
            let reps: u32 = args.get(4).map(|s| s.parse().unwrap()).unwrap_or(1);
            for _ in 0..reps {
                let (t, c) = (Instant::now(), cpu_secs());
                let out = spike_module::compute_vec(a, b);
                println!(
                    "{{\"engine\":\"native\",\"outcome\":0,\"fuel_left\":0,\"wall\":{:.4},\"cpu\":{:.2},\"hash\":\"{}\",\"head\":\"{}\"}}",
                    t.elapsed().as_secs_f64(),
                    cpu_secs() - c,
                    pion_hash(0, 0, &out),
                    hex(&out[..out.len().min(8)])
                );
            }
        }
        "wasm" => {
            let wasm = std::fs::read(&args[2]).unwrap();
            let (a, b): (u64, u64) = (args[3].parse().unwrap(), args[4].parse().unwrap());
            let fuel: i64 = args.get(5).map(|s| s.parse().unwrap()).unwrap_or(i64::MAX);
            let reps: u32 = args.get(6).map(|s| s.parse().unwrap()).unwrap_or(1);
            let mut cfg = Config::new();
            cfg.cranelift_nan_canonicalization(false); // we want to prove the bytecode, not wasmtime
            let engine = Engine::new(&cfg).unwrap();
            let tc = Instant::now();
            let module = Module::new(&engine, &wasm).unwrap();
            let compile = tc.elapsed().as_secs_f64();
            for _ in 0..reps {
                let limits: StoreLimits = StoreLimitsBuilder::new().memory_size(64 << 20).build();
                let mut store = Store::new(&engine, limits);
                store.limiter(|l| l);
                let inst = Instance::new(&mut store, &module, &[]).unwrap();
                let fuel_g = inst.get_global(&mut store, "fuel");
                if let Some(g) = &fuel_g {
                    g.set(&mut store, Val::I64(fuel)).unwrap();
                }
                let run = inst
                    .get_typed_func::<(u32, u64, u64), u32>(&mut store, "run")
                    .unwrap();
                // out_ptr read BEFORE setting the fuel (it consumes some too)
                let out_ptr = inst.get_typed_func::<(), u32>(&mut store, "out_ptr").unwrap();
                let ptr = out_ptr.call(&mut store, ()).unwrap() as usize;
                if let Some(g) = &fuel_g {
                    g.set(&mut store, Val::I64(fuel)).unwrap();
                }
                let (t, c) = (Instant::now(), cpu_secs());
                let r = run.call(&mut store, (0, a, b));
                let wall = t.elapsed().as_secs_f64();
                let cpu = cpu_secs() - c;
                let fuel_left = match &fuel_g {
                    Some(g) => g.get(&mut store).i64().unwrap(),
                    None => 0,
                };
                let (outcome, out) = match r {
                    Ok(n) => {
                        let mem = inst.get_memory(&mut store, "memory").unwrap();
                        (0u8, mem.data(&store)[ptr..ptr + n as usize].to_vec())
                    }
                    Err(_) if fuel_left < 0 => (1u8, vec![]),
                    Err(_) => (2u8, vec![]),
                };
                println!(
                    "{{\"engine\":\"wasmtime\",\"outcome\":{outcome},\"fuel_left\":{fuel_left},\"compile\":{compile:.3},\"wall\":{wall:.4},\"cpu\":{cpu:.2},\"hash\":\"{}\",\"head\":\"{}\"}}",
                    pion_hash(outcome, fuel_left, &out),
                    hex(&out[..out.len().min(8)])
                );
            }
        }
        "pion" => {
            for line in std::io::stdin().lock().lines() {
                let line = line.unwrap();
                let mut it = line.split_whitespace();
                let outcome: u8 = it.next().unwrap().parse().unwrap();
                let fuel_left: i64 = it.next().unwrap().parse().unwrap();
                let out = unhex(it.next().unwrap_or(""));
                println!("{}", pion_hash(outcome, fuel_left, &out));
            }
        }
        m => panic!("unknown mode {m}"),
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
