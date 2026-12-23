//! Forge of the spike (throwaway): validates a module, refuses imports and
//! non-deterministic features, injects a fuel counter and canonicalizes NaNs.
//!
//! Usage: spike-forge <input.wasm> <output.wasm> [--no-fuel] [--no-nan]
//!
//! Fuel: an exported mutable i64 global, `fuel`. At the start of each linear
//! segment (function entry, after any control operator), we subtract the
//! number of **original** operators in the segment; if the global drops below 0:
//! `unreachable`. The stopping point therefore depends only on the bytecode.
//!
//! NaN: after each float operator whose resulting NaN has bits left unspecified
//! by WASM (arithmetic, sqrt, min/max, rounding, promote/demote),
//! we replace any NaN with the positive canonical NaN (0x7fc00000 / 0x7ff8...).

use std::convert::Infallible;
use wasm_encoder::reencode::{Error as ReError, Reencode};
use wasm_encoder::{
    CodeSection, ConstExpr, ExportKind, ExportSection, Function, GlobalSection, GlobalType,
    Instruction as I, ValType,
};
use wasmparser::{Operator as O, Parser, Payload, Validator, WasmFeatures};

#[derive(Clone, Copy, PartialEq)]
enum NanMode {
    Off,
    /// after each operator that can produce a NaN (like cranelift)
    Eager,
    /// only where the bits of a float become observable:
    /// store, reinterpret, sign of copysign, float global.set
    Sink,
}

struct Forge {
    fuel: bool,
    nan: NanMode,
    /// float type of each global (0 = not a float, 32, 64)
    global_float: Vec<u8>,
    /// index of the `fuel` global (= number of original globals)
    fuel_global: u32,
    /// number of parameters of each defined function, in order
    params: Vec<u32>,
    next_func: usize,
    stats: Stats,
}

#[derive(Default, Debug)]
struct Stats {
    ops: u64,
    segments: u64,
    nan_sites: u64,
}

fn is_boundary(op: &O) -> bool {
    matches!(
        op,
        O::Block { .. }
            | O::Loop { .. }
            | O::If { .. }
            | O::Else
            | O::End
            | O::Br { .. }
            | O::BrIf { .. }
            | O::BrTable { .. }
            | O::Return
            | O::Unreachable
            | O::Call { .. }
            | O::CallIndirect { .. }
            | O::ReturnCall { .. }
            | O::ReturnCallIndirect { .. }
            | O::BrOnNull { .. }
            | O::BrOnNonNull { .. }
    )
}

/// 32 = f32, 64 = f64, 0 = no NaN to canonicalize.
fn nan_width(op: &O) -> u8 {
    match op {
        O::F32Add
        | O::F32Sub
        | O::F32Mul
        | O::F32Div
        | O::F32Sqrt
        | O::F32Min
        | O::F32Max
        | O::F32Ceil
        | O::F32Floor
        | O::F32Trunc
        | O::F32Nearest
        | O::F32DemoteF64 => 32,
        O::F64Add
        | O::F64Sub
        | O::F64Mul
        | O::F64Div
        | O::F64Sqrt
        | O::F64Min
        | O::F64Max
        | O::F64Ceil
        | O::F64Floor
        | O::F64Trunc
        | O::F64Nearest
        | O::F64PromoteF32 => 64,
        _ => 0,
    }
}

impl Reencode for Forge {
    type Error = Infallible;

    fn parse_global_section(
        &mut self,
        globals: &mut GlobalSection,
        section: wasmparser::GlobalSectionReader<'_>,
    ) -> Result<(), ReError<Infallible>> {
        wasm_encoder::reencode::utils::parse_global_section(self, globals, section)?;
        if self.fuel {
            globals.global(
                GlobalType {
                    val_type: ValType::I64,
                    mutable: true,
                    shared: false,
                },
                &ConstExpr::i64_const(0),
            );
        }
        Ok(())
    }

    fn parse_export_section(
        &mut self,
        exports: &mut ExportSection,
        section: wasmparser::ExportSectionReader<'_>,
    ) -> Result<(), ReError<Infallible>> {
        wasm_encoder::reencode::utils::parse_export_section(self, exports, section)?;
        if self.fuel {
            exports.export("fuel", ExportKind::Global, self.fuel_global);
        }
        Ok(())
    }

    fn parse_custom_section(
        &mut self,
        _module: &mut wasm_encoder::Module,
        _section: wasmparser::CustomSectionReader<'_>,
    ) -> Result<(), ReError<Infallible>> {
        Ok(()) // custom sections removed: canonical module, smaller
    }

    fn parse_function_body(
        &mut self,
        code: &mut CodeSection,
        func: wasmparser::FunctionBody<'_>,
    ) -> Result<(), ReError<Infallible>> {
        let nparams = self.params[self.next_func];
        self.next_func += 1;
        let mut locals = Vec::new();
        let mut nlocals = nparams;
        for pair in func.get_locals_reader().unwrap() {
            let (cnt, ty) = pair.unwrap();
            nlocals += cnt;
            locals.push((cnt, self.val_type(ty)?));
        }
        let (t32, t64) = (nlocals, nlocals + 1);
        if self.nan != NanMode::Off {
            locals.push((1, ValType::F32));
            locals.push((1, ValType::F64));
        }
        let mut f = Function::new(locals);

        let ops: Vec<O> = func
            .get_operators_reader()
            .unwrap()
            .into_iter()
            .map(|o| o.unwrap())
            .collect();
        // cost of each segment, indexed by its first operator
        let mut seg_cost = vec![0u64; ops.len()];
        let mut start = 0usize;
        for (i, op) in ops.iter().enumerate() {
            seg_cost[start] += 1;
            if is_boundary(op) {
                start = i + 1;
                if start == ops.len() {
                    break;
                }
            }
        }
        let mut at_start = true;
        for (i, op) in ops.iter().enumerate() {
            self.stats.ops += 1;
            if self.fuel && at_start {
                self.stats.segments += 1;
                let g = self.fuel_global;
                f.instruction(&I::GlobalGet(g));
                f.instruction(&I::I64Const(seg_cost[i] as i64));
                f.instruction(&I::I64Sub);
                f.instruction(&I::GlobalSet(g));
                f.instruction(&I::GlobalGet(g));
                f.instruction(&I::I64Const(0));
                f.instruction(&I::I64LtS);
                f.instruction(&I::If(wasm_encoder::BlockType::Empty));
                f.instruction(&I::Unreachable);
                f.instruction(&I::End);
            }
            at_start = is_boundary(op);
            let w_eager = if self.nan == NanMode::Eager {
                nan_width(op)
            } else {
                0
            };
            let w_sink = if self.nan == NanMode::Sink {
                sink_width(op, &self.global_float)
            } else {
                0
            };
            if w_sink != 0 {
                self.stats.nan_sites += 1;
                canon(&mut f, w_sink, t32, t64);
            }
            f.instruction(&self.instruction(op.clone())?);
            if w_eager != 0 {
                self.stats.nan_sites += 1;
                canon(&mut f, w_eager, t32, t64);
            }
        }
        code.function(&f);
        Ok(())
    }
}

/// Replaces the float on top of the stack with the canonical NaN if it is NaN.
fn canon(f: &mut Function, w: u8, t32: u32, t64: u32) {
    {
        {
            if w == 32 {
                f.instruction(&I::LocalTee(t32));
                f.instruction(&I::F32Const(f32::from_bits(0x7fc0_0000).into()));
                f.instruction(&I::LocalGet(t32));
                f.instruction(&I::LocalGet(t32));
                f.instruction(&I::F32Eq);
            } else {
                f.instruction(&I::LocalTee(t64));
                f.instruction(&I::F64Const(f64::from_bits(0x7ff8_0000_0000_0000).into()));
                f.instruction(&I::LocalGet(t64));
                f.instruction(&I::LocalGet(t64));
                f.instruction(&I::F64Eq);
            }
            f.instruction(&I::Select);
        }
    }
}

/// "Sink" operators: they make the bits of the float on top of the stack observable.
fn sink_width(op: &O, global_float: &[u8]) -> u8 {
    match op {
        O::F32Store { .. } | O::I32ReinterpretF32 | O::F32Copysign => 32,
        O::F64Store { .. } | O::I64ReinterpretF64 | O::F64Copysign => 64,
        O::GlobalSet { global_index } => *global_float.get(*global_index as usize).unwrap_or(&0),
        _ => 0,
    }
}

fn features() -> WasmFeatures {
    // What rustc emits by default, with nothing non-deterministic:
    // no threads, no SIMD (nor relaxed), no memory64, no exceptions.
    WasmFeatures::MUTABLE_GLOBAL
        | WasmFeatures::SATURATING_FLOAT_TO_INT
        | WasmFeatures::SIGN_EXTENSION
        | WasmFeatures::MULTI_VALUE
        | WasmFeatures::BULK_MEMORY
        | WasmFeatures::REFERENCE_TYPES
        | WasmFeatures::FLOATS
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (inp, out) = (&args[1], &args[2]);
    let fuel = !args.iter().any(|a| a == "--no-fuel");
    let nan = if args.iter().any(|a| a == "--no-nan") {
        NanMode::Off
    } else if args.iter().any(|a| a == "--nan-sink") {
        NanMode::Sink
    } else {
        NanMode::Eager
    };
    let wasm = std::fs::read(inp).expect("read");

    // 1. strict validation
    Validator::new_with_features(features())
        .validate_all(&wasm)
        .unwrap_or_else(|e| panic!("module refused: {e}"));

    // 2. inventory: no import, function types, number of globals
    let mut types: Vec<u32> = Vec::new();
    let mut params = Vec::new();
    let mut nglobals = 0u32;
    let mut global_float = Vec::new();
    for p in Parser::new(0).parse_all(&wasm) {
        match p.unwrap() {
            Payload::ImportSection(r) => {
                if r.count() > 0 {
                    panic!("module refused: {} import(s)", r.count());
                }
            }
            Payload::TypeSection(r) => {
                for rg in r.into_iter_err_on_gc_types() {
                    types.push(rg.unwrap().params().len() as u32);
                }
            }
            Payload::FunctionSection(r) => {
                for t in r {
                    params.push(types[t.unwrap() as usize]);
                }
            }
            Payload::GlobalSection(r) => {
                nglobals = r.count();
                for g in r {
                    global_float.push(match g.unwrap().ty.content_type {
                        wasmparser::ValType::F32 => 32,
                        wasmparser::ValType::F64 => 64,
                        _ => 0,
                    });
                }
            }
            _ => {}
        }
    }
    assert!(
        nglobals > 0,
        "spike: the module must have a global section"
    );

    let mut forge = Forge {
        fuel,
        nan,
        global_float,
        fuel_global: nglobals,
        params,
        next_func: 0,
        stats: Stats::default(),
    };
    let mut module = wasm_encoder::Module::new();
    forge
        .parse_core_module(&mut module, Parser::new(0), &wasm)
        .expect("reencoding");
    let bytes = module.finish();
    Validator::new_with_features(features())
        .validate_all(&bytes)
        .unwrap_or_else(|e| panic!("invalid output: {e}"));
    std::fs::write(out, &bytes).unwrap();
    eprintln!(
        "forge: {} -> {} bytes, {:?}, fuel={fuel} nan={}",
        wasm.len(),
        bytes.len(),
        forge.stats,
        match nan {
            NanMode::Off => "off",
            NanMode::Eager => "eager",
            NanMode::Sink => "sink",
        }
    );
}
