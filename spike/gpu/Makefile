# GPU trial. `make native` then `make web` on each machine; results land in results/.
PORT ?= 8137
NAME ?= $(shell uname -s | tr A-Z a-z)-$(shell uname -m)

.PHONY: native web check
check:
	@command -v cargo >/dev/null || { echo "Rust is missing: https://rustup.rs"; exit 1; }

native: check
	RUSTFLAGS="-C target-cpu=native" cargo build --release --locked
	@mkdir -p results
	./target/release/gpu > results/native-$(NAME).txt; s=$$?; cat results/native-$(NAME).txt; exit $$s

web:
	@command -v python3 >/dev/null || { echo "python3 is missing"; exit 1; }
	@echo "Open http://localhost:$(PORT)/ in each browser, click Run, then Copy the result. Ctrl-C to stop."
	python3 -m http.server $(PORT) --bind 127.0.0.1 --directory web
