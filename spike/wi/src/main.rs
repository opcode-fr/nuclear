//! spike-wi <input.wasm> <output.wasm>: gas_metering from wasm-instrument, mutable global backend.
use wasm_instrument::gas_metering::{self, mutable_global::Injector as MutableGlobalInjector, ConstantCostRules};
use wasm_instrument::parity_wasm::{deserialize_buffer, serialize};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let module = match deserialize_buffer(&bytes) {
        Ok(m) => m,
        Err(e) => { eprintln!("parity-wasm refuses the module: {e:?}"); std::process::exit(2) }
    };
    let backend = MutableGlobalInjector::new("fuel");
    match gas_metering::inject(module, backend, &ConstantCostRules::new(1, 0, 1)) {
        Ok(m) => { std::fs::write(&a[2], serialize(m).unwrap()).unwrap(); eprintln!("ok"); }
        Err(_) => { eprintln!("inject failed"); std::process::exit(3) }
    }
}
