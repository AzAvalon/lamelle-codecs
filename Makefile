# Every task of lamelle-codecs, the same on a laptop and in CI: each CI job runs one or more of
# these targets. CONTRIBUTING.md lists the tools they need.

SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c

# The crates the targets below work on (CI: the crates a pull request touches, see
# .github/scripts/changed_crates.py); every crate of crates/ by default
CRATES ?= $(notdir $(patsubst %/,%,$(dir $(wildcard crates/*/Cargo.toml))))
PKGS = $(foreach c,$(CRATES),-p $(c))
# the variable capping a crate's vector kernels: lamelle-jpeg -> LAMELLE_JPEG_SIMD
simd-var = $(subst -,_,$(shell echo $(1) | tr a-z A-Z))_SIMD

# The pinned nightly of the CI image (cargo-fuzz), else the latest
NIGHTLY ?= $(or $(RUST_NIGHTLY),nightly)

.PHONY: fmt lint lint-bench hack rules parity pull-corpus check-corpus bench bench-wasm bench-site bench-preview fuzz-build fuzz asan msan miri coverage test test-isa test-wasm test-baseline-cpu test-32bit check-targets pre-commit

## Formats the code (`make lint` checks it).
fmt:
	cargo fmt --all

## rustfmt, clippy on every feature set, rustdoc.
lint:
	cargo fmt --all --check
	cargo clippy $(PKGS) --all-targets --all-features -- -D warnings
	cargo clippy $(PKGS) --all-targets --no-default-features -- -D warnings
	RUSTDOCFLAGS="-D warnings" cargo doc $(PKGS) --no-deps --all-features

## clippy on the bench crate (bench/), which builds on every crate.
lint-bench:
	cargo clippy -p lamelle-codecs-bench --all-targets --all-features -- -D warnings

## The scripts of the bench site and of the CI, and their tests (no build).
rules:
	cd bench/ci && python3 -m unittest -q test_pages
	cd .github/scripts && python3 -m unittest -q test_changed_crates

## Every Cargo feature of each crate builds alone.
hack:
	cargo hack check $(PKGS) --each-feature --no-dev-deps

## The commit hooks on the whole tree (.pre-commit-config.yaml).
pre-commit:
	CI=1 uvx prek@0.5.12 run --all-files --show-diff-on-failure

## Unit and integration tests (every feature, then without the vector kernels: no unsafe code),
## then the doc tests.
test:
	cargo nextest run $(PKGS) --all-features --no-fail-fast
	cargo nextest run $(PKGS) --no-default-features --no-fail-fast
	cargo test $(PKGS) --doc --all-features

## The tests with the vector kernels capped at each instruction set below the processor's best
## (<CRATE>_SIMD, e.g. LAMELLE_JPEG_SIMD): on x86-64, scalar and SSE2 besides AVX2.
ISAS ?= $(if $(filter x86_64,$(shell uname -m)),scalar sse2,scalar)
test-isa:
	$(foreach c,$(CRATES),for isa in $(ISAS); do \
		$(call simd-var,$(c))=$$isa cargo nextest run -p $(c) --all-features --no-fail-fast; done;)

## Node.js 24 or newer runs the WebAssembly targets (the only runtime measured and tested).
NODE_CHECK = node -e 'if (+process.versions.node.split(".")[0] < 24) { console.error("Node.js 24 or newer is needed, found " + process.version); process.exit(1) }'

## The tests compiled to WebAssembly (wasm32-wasip1), with SIMD, with SIMD and relaxed-simd, and
## without, run by Node.js 24.
test-wasm:
	$(NODE_CHECK)
	for simd in +simd128 +simd128,+relaxed-simd -simd128; do \
		CARGO_TARGET_WASM32_WASIP1_RUNNER="node $(CURDIR)/tools/wasi-run.mjs" RUSTFLAGS="-C target-feature=$$simd" \
			cargo test --release $(PKGS) --all-features --target wasm32-wasip1 || exit 1; \
	done

## Pixels against libjpeg-turbo (the turbojpeg crate, built from source: needs cmake and nasm) on
## the synthetic files and on the directories of LAMELLE_JPEG_CORPUS (`:`-separated; real tiles
## are not in the repository), in every format and at every scale, at each ISA cap of ISAS too.
parity:
	cargo test --profile ci -p lamelle-codecs-bench --test parity
	for isa in $(ISAS); do LAMELLE_JPEG_SIMD=$$isa cargo test --profile ci -p lamelle-codecs-bench --test parity; done

## x86-64 without the repository's x86-64-v3 default (.cargo/config.toml).
test-baseline-cpu:
	RUSTFLAGS="-C target-cpu=x86-64" cargo nextest run $(PKGS) --all-features --no-fail-fast

## The tests on i686 Linux, a 32-bit target (needs gcc-multilib).
test-32bit:
	cargo nextest run $(PKGS) --target i686-unknown-linux-gnu --all-features --no-fail-fast

## The other targets build: WebAssembly with SIMD (and relaxed-simd) and without, Linux and Apple
## arm64.
check-targets:
	cargo clippy $(PKGS) --all-features --target wasm32-unknown-unknown -- -D warnings
	RUSTFLAGS="-C target-feature=+simd128,+relaxed-simd" cargo clippy $(PKGS) --all-features --target wasm32-unknown-unknown -- -D warnings
	RUSTFLAGS="-C target-feature=-simd128" cargo check $(PKGS) --all-features --target wasm32-unknown-unknown
	cargo clippy $(PKGS) --all-features --target aarch64-unknown-linux-gnu -- -D warnings
	cargo clippy $(PKGS) --all-features --target aarch64-apple-darwin -- -D warnings

# The machine's target: cargo-fuzz builds for its own target by default, which is musl when it was
# installed as a static binary (as in the CI image)
HOST := $(shell rustc -vV | sed -n 's/^host: //p')

## Every fuzz target of each crate with a fuzz/ directory builds (nightly, AddressSanitizer). The
## seeds and regressions replay in a normal test (fuzzing::tests).
fuzz-build:
	$(foreach c,$(CRATES),$(if $(wildcard crates/$(c)/fuzz/Cargo.toml),\
		(cd crates/$(c) && cargo +$(NIGHTLY) fuzz build -a --target $(HOST));))

## One fuzz target of FUZZ_CRATE (FUZZ_TARGET: for lamelle-jpeg decode, tables, differential or
## header) for FUZZ_SECONDS, from its seeds (differential: those of decode) and the corpus of
## earlier runs (fuzz/corpus/<target>). Failing inputs go to fuzz/artifacts/<target>.
## <CRATE>_SIMD caps the instruction set.
FUZZ_SECONDS ?= 60
FUZZ_CRATE ?= lamelle-jpeg
FUZZ_TARGET ?= decode
FUZZ_SEEDS = $(if $(filter differential,$(FUZZ_TARGET)),decode,$(FUZZ_TARGET))
fuzz:
	mkdir -p crates/$(FUZZ_CRATE)/fuzz/corpus/$(FUZZ_TARGET)
	cd crates/$(FUZZ_CRATE) && cargo +$(NIGHTLY) fuzz run -a --target $(HOST) $(FUZZ_TARGET) \
		fuzz/corpus/$(FUZZ_TARGET) fuzz/seeds/$(FUZZ_SEEDS) -- \
		-max_total_time=$(FUZZ_SECONDS) -rss_limit_mb=2048 -max_len=65536 -timeout=30

## The tests under AddressSanitizer (nightly): the Rust code and its standard library
## instrumented (-Zbuild-std); --target keeps build scripts uninstrumented. Out-of-bounds loads
## and stores of the vector kernels show here.
asan:
	RUSTFLAGS="-Zsanitizer=address" CARGO_PROFILE_DEV_DEBUG=line-tables-only ASAN_OPTIONS=detect_leaks=1 \
		cargo +$(NIGHTLY) nextest run $(PKGS) --all-features --no-fail-fast \
		-Zbuild-std --target $(HOST)

## The same under MemorySanitizer: reads of uninitialised memory (no C code to instrument).
msan:
	LAMELLE_TEST_REDUCED=1 RUSTFLAGS="-Zsanitizer=memory -Zsanitizer-memory-track-origins" CARGO_PROFILE_DEV_DEBUG=line-tables-only \
		cargo +$(NIGHTLY) nextest run --profile msan $(PKGS) --all-features --no-fail-fast \
		-Zbuild-std --target $(HOST)

## Miri (nightly) on the unit tests, the vector kernels' included (Miri runs SSE2 and AVX2
## intrinsics): undefined behaviour in the unsafe code. Under Miri the tests take fewer inputs.
miri:
	MIRIFLAGS=-Zmiri-disable-isolation cargo +$(NIGHTLY) miri nextest run $(PKGS) --lib \
		--all-features --no-fail-fast

## Coverage of the tests (cargo-llvm-cov), as lcov.info.
coverage:
	cargo llvm-cov clean --workspace
	CARGO_PROFILE_DEV_DEBUG=0 cargo llvm-cov nextest $(PKGS) --all-features --lcov --output-path lcov.info

# The tile corpora of the benchmark and of `make parity` in CI: a prefix of the slide bucket of
# lamelle (Cloudflare R2, read with the AWS CLI and the AWS_* variables), one directory per
# corpus, listed with their SHA-256 in bench/corpus.tsv.
CORPUS_BUCKET ?= s3://lamelle-ci-assets/codecs/jpeg
CORPUS_DIR ?= $(CURDIR)/target/corpus
BENCH_OUT ?= $(CURDIR)/target/bench
BENCH_WASM_OUT ?= $(CURDIR)/target/bench-wasm
BENCH_ROUNDS ?= 7
BENCH_REPS ?= 5
BENCH_CORPORA ?= svs philips ndpi bif rgb gray progressive
# one core: the second when there is one (the first takes the interrupts)
BENCH_CPU ?= $(shell [ "$$(nproc)" -gt 1 ] && echo 1 || echo 0)

## Downloads the corpora to CORPUS_DIR, then checks them.
pull-corpus:
	mkdir -p $(CORPUS_DIR)
	aws s3 sync --only-show-errors --size-only $(CORPUS_BUCKET)/ $(CORPUS_DIR)/
	$(MAKE) check-corpus

## Every file of bench/corpus.tsv is in CORPUS_DIR with its SHA-256.
check-corpus:
	cd $(CORPUS_DIR) && grep -v '^#' $(CURDIR)/bench/corpus.tsv | awk -F'\t' '{print $$2 "  " $$1}' | sha256sum --check --quiet

## The benchmark (bench/README.md): every decoder on each corpus of BENCH_CORPORA, RGB into a
## buffer, on core BENCH_CPU; pixels checked against libjpeg-turbo first. Results in BENCH_OUT.
bench:
	cargo build --release --locked -p lamelle-codecs-bench
	taskset -c $(BENCH_CPU) target/release/lamelle-codecs-bench run --rounds $(BENCH_ROUNDS) --reps $(BENCH_REPS) \
		$(foreach c,$(BENCH_CORPORA),--corpus $(c)=$(CORPUS_DIR)/$(c)) \
		--flags "$$(rustc -V), RUSTFLAGS from .cargo/config.toml" --out $(BENCH_OUT)

## The same on WebAssembly (wasm32-wasip1) under Node.js 24 (tools/wasi-run.mjs): lamelle-jpeg with
## simd128, with simd128 and relaxed-simd, and without either, zune-jpeg and petunia-jpeg, as external decoders of the native harness
## (pixels checked against libjpeg-turbo's hashes), scenario "rgb wasm32". Results in
## BENCH_WASM_OUT.
WASM_BENCH = target/wasm32-wasip1/release/lamelle-codecs-bench.wasm
WASM_BENCH_SCALAR = target/wasm-scalar/wasm32-wasip1/release/lamelle-codecs-bench.wasm
WASM_BENCH_RELAXED = target/wasm-relaxed/wasm32-wasip1/release/lamelle-codecs-bench.wasm
bench-wasm:
	$(NODE_CHECK)
	cargo build --release --locked -p lamelle-codecs-bench
	RUSTFLAGS="-C target-feature=+simd128" cargo build --release --locked -p lamelle-codecs-bench --target wasm32-wasip1
	RUSTFLAGS="-C target-feature=-simd128" cargo build --release --locked -p lamelle-codecs-bench --target wasm32-wasip1 --target-dir target/wasm-scalar
	RUSTFLAGS="-C target-feature=+simd128,+relaxed-simd" cargo build --release --locked -p lamelle-codecs-bench --target wasm32-wasip1 --target-dir target/wasm-relaxed
	mkdir -p $(BENCH_WASM_OUT)/bin
	for side in lamelle-jpeg@simd:$(WASM_BENCH):lamelle-jpeg lamelle-jpeg@relaxed:$(WASM_BENCH_RELAXED):lamelle-jpeg \
		lamelle-jpeg@scalar:$(WASM_BENCH_SCALAR):lamelle-jpeg \
		zune-jpeg:$(WASM_BENCH):zune-jpeg petunia-jpeg:$(WASM_BENCH):petunia-jpeg; do \
		IFS=: read -r id wasm decoder <<< "$$side"; \
		printf '#!/bin/sh\nexec node --no-warnings %s %s external %s "$$@"\n' \
			$(CURDIR)/tools/wasi-run.mjs $(CURDIR)/$$wasm $$decoder > $(BENCH_WASM_OUT)/bin/$$id; \
		chmod +x $(BENCH_WASM_OUT)/bin/$$id; \
	done
	taskset -c $(BENCH_CPU) target/release/lamelle-codecs-bench run --decoders none --scenario "rgb wasm32" \
		--rounds $(BENCH_ROUNDS) --reps $(BENCH_REPS) \
		$(foreach c,$(BENCH_CORPORA),--corpus $(c)=$(CORPUS_DIR)/$(c)) \
		$(foreach d,lamelle-jpeg@simd lamelle-jpeg@relaxed lamelle-jpeg@scalar zune-jpeg petunia-jpeg,--external $(d)=$(BENCH_WASM_OUT)/bin/$(d)) \
		--flags "$$(rustc -V), wasm32-wasip1 (+simd128 / +simd128,+relaxed-simd / -simd128), Node.js $$(node -v)" --out $(BENCH_WASM_OUT)

## The bench site from BENCH_OUT alone (no history), in target/site, as the pages job writes it.
bench-site:
	rm -rf target/site-artifacts && mkdir -p target/site-artifacts/extra-0-1-bench-local
	cp $(BENCH_OUT)/summary.json target/site-artifacts/extra-0-1-bench-local/
	python3 -I bench/ci/pages.py --artifacts target/site-artifacts --site "" --out target/site \
		--sha $$(git rev-parse HEAD) --ref develop --event local --run-url local \
		--date "$$(git show -s --format=%cI HEAD)" --message "$$(git show -s --format=%s HEAD)"

## Serves target/site on PORT (default 18767).
PORT ?= 18767
bench-preview:
	cd target/site && python3 -m http.server $(PORT)
