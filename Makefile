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

.PHONY: fmt static lint lint-bench hack audit rules parity pull-corpus check-corpus bench bench-jpeg bench-zstd bench-jxr bench-wasm bench-wasm-jpeg bench-wasm-zstd bench-site bench-preview fuzz-build fuzz asan msan miri coverage test test-isa test-wasm test-baseline-cpu test-32bit check-targets pre-commit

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

## The static checks of the CI's `static` job: lint, hack and check-targets.
static: lint hack check-targets

## cargo-deny (deny.toml): advisories (RustSec), licences, duplicate crates and sources of the
## workspace; the RustSec advisories of each fuzz/Cargo.lock (the fuzz targets, not distributed).
audit:
	cargo deny check
	$(foreach m,$(wildcard crates/*/fuzz/Cargo.toml),cargo deny --manifest-path $(m) check advisories;)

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
		cargo +$(NIGHTLY) nextest run --profile asan $(PKGS) --all-features --no-fail-fast \
		-Zbuild-std --target $(HOST)

## The same under MemorySanitizer: reads of uninitialised memory. The C code of the tests (libzstd,
## lamelle-zstd's reference) is instrumented too (clang): what it writes counts as initialised.
MSAN_CFLAGS = -fsanitize=memory -fsanitize-memory-track-origins
msan:
	LAMELLE_TEST_REDUCED=1 RUSTFLAGS="-Zsanitizer=memory -Zsanitizer-memory-track-origins" CARGO_PROFILE_DEV_DEBUG=line-tables-only \
		CC_$(subst -,_,$(HOST))=clang CFLAGS_$(subst -,_,$(HOST))="$(MSAN_CFLAGS)" \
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

# The corpora of the benchmark and of `make parity` in CI: prefixes of the slide bucket of lamelle
# (Cloudflare R2, read with the AWS CLI and the AWS_* variables), one per codec, one directory per
# corpus: JPEG tiles under CORPUS_ROOT/jpeg (bench/corpus.tsv), zstd frames under CORPUS_ROOT/zstd
# (bench/corpus-zstd.tsv), JPEG XR files under CORPUS_ROOT/jxr (bench/corpus-jxr.tsv), each file
# with its SHA-256.
CORPUS_ROOT ?= s3://lamelle-ci-assets/codecs
CORPUS_BUCKET ?= $(CORPUS_ROOT)/jpeg
CORPUS_DIR ?= $(CURDIR)/target/corpus
ZSTD_CORPUS_BUCKET ?= $(CORPUS_ROOT)/zstd
ZSTD_CORPUS_DIR ?= $(CURDIR)/target/corpus-zstd
JXR_CORPUS_BUCKET ?= $(CORPUS_ROOT)/jxr
JXR_CORPUS_DIR ?= $(CURDIR)/target/corpus-jxr
BENCH_OUT ?= $(CURDIR)/target/bench
BENCH_WASM_OUT ?= $(CURDIR)/target/bench-wasm
BENCH_ROUNDS ?= 7
BENCH_REPS ?= 5
BENCH_CORPORA ?= svs philips ndpi bif rgb gray progressive
BENCH_ZSTD_CORPORA ?= czi-zstd0 czi-zstd1 gray16-l01 gray16-l03 gray16-l03-checksum gray16-l09 \
	gray16-l19 tiff-l3 tiff-l9 tiff-l3-checksum
# one core: the second when there is one (the first takes the interrupts)
BENCH_CPU ?= $(shell [ "$$(nproc)" -gt 1 ] && echo 1 || echo 0)

# The corpus of each codec: its bucket, its directory and its list (bench/).
CORPUS.jpeg = $(CORPUS_BUCKET) $(CORPUS_DIR) corpus.tsv
CORPUS.zstd = $(ZSTD_CORPUS_BUCKET) $(ZSTD_CORPUS_DIR) corpus-zstd.tsv
CORPUS.jxr = $(JXR_CORPUS_BUCKET) $(JXR_CORPUS_DIR) corpus-jxr.tsv
# the codecs whose corpora pull-corpus and check-corpus take
CODECS ?= jpeg zstd jxr

## Downloads the corpora of CODECS (default every codec: jpeg zstd jxr) to CORPUS_DIR,
## ZSTD_CORPUS_DIR and JXR_CORPUS_DIR, then checks them.
pull-corpus:
	$(foreach c,$(CODECS),mkdir -p $(word 2,$(CORPUS.$(c))) && \
		aws s3 sync --only-show-errors --size-only $(word 1,$(CORPUS.$(c)))/ $(word 2,$(CORPUS.$(c)))/ && ) true
	$(MAKE) check-corpus

## Every file of the list of each codec of CODECS (bench/corpus.tsv, bench/corpus-zstd.tsv,
## bench/corpus-jxr.tsv) is in its directory, with its SHA-256.
check-corpus:
	$(foreach c,$(CODECS),(cd $(word 2,$(CORPUS.$(c))) && grep -v '^#' $(CURDIR)/bench/$(word 3,$(CORPUS.$(c))) \
		| awk -F'\t' '{print $$2 "  " $$1}' | sha256sum --check --quiet) && ) true

## The benchmark (bench/README.md), one run on core BENCH_CPU: every JPEG decoder on each corpus
## of BENCH_CORPORA, RGB into a buffer, pixels checked against libjpeg-turbo first; every zstd
## decoder on each corpus of BENCH_ZSTD_CORPORA, into a buffer, bytes checked against libzstd
## first. Results in BENCH_OUT.
bench:
	cargo build --release --locked -p lamelle-codecs-bench
	taskset -c $(BENCH_CPU) target/release/lamelle-codecs-bench run --rounds $(BENCH_ROUNDS) --reps $(BENCH_REPS) \
		$(foreach c,$(BENCH_CORPORA),--corpus $(c)=$(CORPUS_DIR)/$(c)) \
		$(foreach c,$(BENCH_ZSTD_CORPORA),--zstd-corpus $(c)=$(ZSTD_CORPUS_DIR)/$(c)) \
		--flags "$$(rustc -V), RUSTFLAGS from .cargo/config.toml" --out $(BENCH_OUT)

## The benchmark of one codec: `make bench` without the corpora of the other.
bench-jpeg:
	$(MAKE) bench BENCH_ZSTD_CORPORA=
bench-zstd:
	$(MAKE) bench BENCH_CORPORA=

# JPEG XR (bench/src/bin/bench-jxr.rs), the corpora of JXR_CORPUS_DIR. jxrlib, the C reference,
# is an external decoder built from a jxrlib source tree (JXRLIB_DIR) by bench/jxrlib/build.sh;
# without JXRLIB_DIR it is left out.
JXR_CORPORA ?= zeiss-2056 zeiss-1024 zeiss-small zeiss-bgr48 syn-gray8 syn-gray16 syn-rgb24 syn-rgb48 syn-chroma
JXR_BENCH_OUT ?= $(CURDIR)/target/bench-jxr
JXR_BENCH_ROUNDS ?= 9
JXR_BENCH_REPS ?= $(BENCH_REPS)
JXRLIB_DIR ?=

## The JPEG XR benchmark: lamelle-jxr, jxr, petunia-jpeg-xr, openreadout-jpegxr (and jxrlib with
## JXRLIB_DIR) on each corpus of JXR_CORPORA, at full size, 1/4 and 1/16, on core BENCH_CPU;
## pixels checked against jxr first. Results in JXR_BENCH_OUT.
bench-jxr:
	cargo build --release --locked -p lamelle-codecs-bench --bin bench-jxr
	$(if $(JXRLIB_DIR),bench/jxrlib/build.sh $(JXRLIB_DIR) $(JXR_BENCH_OUT)/jxrlib)
	taskset -c $(BENCH_CPU) target/release/bench-jxr run --rounds $(JXR_BENCH_ROUNDS) --reps $(JXR_BENCH_REPS) \
		$(foreach c,$(JXR_CORPORA),--corpus $(c)=$(JXR_CORPUS_DIR)/$(c)) \
		$(if $(JXRLIB_DIR),--external jxrlib=$(JXR_BENCH_OUT)/jxrlib/jxrlib-bench) \
		--flags "$$(rustc -V), RUSTFLAGS from .cargo/config.toml" --out $(JXR_BENCH_OUT)

## The same on WebAssembly (wasm32-wasip1) under Node.js 24 (tools/wasi-run.mjs): lamelle-jpeg with
## simd128, with simd128 and relaxed-simd, and without either, zune-jpeg and petunia-jpeg;
## lamelle-zstd with and without simd128, ruzstd and petunia-zstd. External decoders of the native
## harness (pixels and bytes checked against libjpeg-turbo's and libzstd's hashes), scenarios
## "rgb wasm32" and "zstd wasm32". Results in BENCH_WASM_OUT. A side:
## <id>:<wasm>:<subcommand>:<decoder>.
WASM_BENCH = target/wasm32-wasip1/release/lamelle-codecs-bench.wasm
WASM_BENCH_SCALAR = target/wasm-scalar/wasm32-wasip1/release/lamelle-codecs-bench.wasm
WASM_BENCH_RELAXED = target/wasm-relaxed/wasm32-wasip1/release/lamelle-codecs-bench.wasm
WASM_JPEG = lamelle-jpeg@simd lamelle-jpeg@relaxed lamelle-jpeg@scalar zune-jpeg petunia-jpeg
WASM_ZSTD = lamelle-zstd@simd lamelle-zstd@scalar ruzstd petunia-zstd
WASM_SIDES = lamelle-jpeg@simd:$(WASM_BENCH):external:lamelle-jpeg \
	lamelle-jpeg@relaxed:$(WASM_BENCH_RELAXED):external:lamelle-jpeg \
	lamelle-jpeg@scalar:$(WASM_BENCH_SCALAR):external:lamelle-jpeg \
	zune-jpeg:$(WASM_BENCH):external:zune-jpeg petunia-jpeg:$(WASM_BENCH):external:petunia-jpeg \
	lamelle-zstd@simd:$(WASM_BENCH):external-zstd:lamelle-zstd \
	lamelle-zstd@scalar:$(WASM_BENCH_SCALAR):external-zstd:lamelle-zstd \
	ruzstd:$(WASM_BENCH):external-zstd:ruzstd petunia-zstd:$(WASM_BENCH):external-zstd:petunia-zstd
bench-wasm:
	$(NODE_CHECK)
	cargo build --release --locked -p lamelle-codecs-bench
	RUSTFLAGS="-C target-feature=+simd128" cargo build --release --locked -p lamelle-codecs-bench --target wasm32-wasip1
	RUSTFLAGS="-C target-feature=-simd128" cargo build --release --locked -p lamelle-codecs-bench --target wasm32-wasip1 --target-dir target/wasm-scalar
	RUSTFLAGS="-C target-feature=+simd128,+relaxed-simd" cargo build --release --locked -p lamelle-codecs-bench --target wasm32-wasip1 --target-dir target/wasm-relaxed
	mkdir -p $(BENCH_WASM_OUT)/bin
	for side in $(WASM_SIDES); do \
		IFS=: read -r id wasm command decoder <<< "$$side"; \
		printf '#!/bin/sh\nexec node --no-warnings %s %s %s %s "$$@"\n' \
			$(CURDIR)/tools/wasi-run.mjs $(CURDIR)/$$wasm $$command $$decoder > $(BENCH_WASM_OUT)/bin/$$id; \
		chmod +x $(BENCH_WASM_OUT)/bin/$$id; \
	done
	taskset -c $(BENCH_CPU) target/release/lamelle-codecs-bench run --decoders none \
		--scenario "rgb wasm32" --zstd-scenario "zstd wasm32" --rounds $(BENCH_ROUNDS) --reps $(BENCH_REPS) \
		$(foreach c,$(BENCH_CORPORA),--corpus $(c)=$(CORPUS_DIR)/$(c)) \
		$(foreach c,$(BENCH_ZSTD_CORPORA),--zstd-corpus $(c)=$(ZSTD_CORPUS_DIR)/$(c)) \
		$(foreach d,$(WASM_JPEG),--external $(d)=$(BENCH_WASM_OUT)/bin/$(d)) \
		$(foreach d,$(WASM_ZSTD),--zstd-external $(d)=$(BENCH_WASM_OUT)/bin/$(d)) \
		--flags "$$(rustc -V), wasm32-wasip1 (+simd128 / +simd128,+relaxed-simd / -simd128), Node.js $$(node -v)" --out $(BENCH_WASM_OUT)

## The WebAssembly benchmark of one codec.
bench-wasm-jpeg:
	$(MAKE) bench-wasm BENCH_ZSTD_CORPORA= WASM_ZSTD=
bench-wasm-zstd:
	$(MAKE) bench-wasm BENCH_CORPORA= WASM_JPEG=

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
