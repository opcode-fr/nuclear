# GPU trial. `make native` on a machine with Rust; `make web` serves the page locally (needs Node).
# Online: aws/deploy.py.
PORT ?= 8137
NAME ?= $(shell uname -s | tr A-Z a-z)-$(shell uname -m)

.PHONY: native web page test
native:
	@command -v cargo >/dev/null || { echo "Rust is missing: https://rustup.rs"; exit 1; }
	RUSTFLAGS="-C target-cpu=native" cargo build --release --locked
	@mkdir -p results
	./target/release/gpu > results/native-$(NAME).txt; s=$$?; cat results/native-$(NAME).txt; exit $$s

web:
	@command -v node >/dev/null || { echo "Node is missing: https://nodejs.org"; exit 1; }
	node aws/local.mjs $(PORT)

# Rebuilds web/data.js and web/cpu.wasm from a native run.
page:
	python3 web/build.py < results/native-$(NAME).txt

test:
	python3 test_web.py
