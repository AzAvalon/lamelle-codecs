# Every task of lamelle-codecs, the same on a laptop and in CI: each CI job runs one or more of
# these targets. CONTRIBUTING.md lists the tools they need.

SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c

# The pinned nightly of the CI image (cargo-fuzz), else the latest
NIGHTLY ?= $(or $(RUST_NIGHTLY),nightly)

.PHONY: fmt lint hack parity test test-isa test-wasm test-baseline-cpu test-32bit check-targets pre-commit

## Formats the code (`make lint` checks it).
fmt:
	cargo fmt --all

## rustfmt, clippy on every feature set, rustdoc.
lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	cargo clippy -p lamelle-jpeg --all-targets --no-default-features -- -D warnings
	RUSTDOCFLAGS="-D warnings" cargo doc -p lamelle-jpeg --no-deps --all-features

## Every Cargo feature of each crate builds alone.
hack:
	cargo hack check -p lamelle-jpeg --each-feature --no-dev-deps

## The commit hooks on the whole tree (.pre-commit-config.yaml).
pre-commit:
	CI=1 uvx prek@0.5.12 run --all-files --show-diff-on-failure

## Unit and integration tests (every feature, then without the vector kernels: no unsafe code),
## then the doc tests.
test:
	cargo nextest run -p lamelle-jpeg --all-features --no-fail-fast
	cargo nextest run -p lamelle-jpeg --no-default-features --no-fail-fast
	cargo test -p lamelle-jpeg --doc --all-features

## The tests with the vector kernels capped at each instruction set below the processor's best
## (LAMELLE_JPEG_SIMD): on x86-64, scalar and SSE2 besides AVX2.
ISAS ?= $(if $(filter x86_64,$(shell uname -m)),scalar sse2,scalar)
test-isa:
	for isa in $(ISAS); do LAMELLE_JPEG_SIMD=$$isa cargo nextest run -p lamelle-jpeg --all-features --no-fail-fast; done

## The tests compiled to WebAssembly (wasm32-wasip1), with and without SIMD, run by Node.js.
test-wasm:
	for simd in +simd128 -simd128; do \
		CARGO_TARGET_WASM32_WASIP1_RUNNER="node $(CURDIR)/tools/wasi-run.mjs" RUSTFLAGS="-C target-feature=$$simd" \
			cargo test --release -p lamelle-jpeg --all-features --target wasm32-wasip1; \
	done

## Pixels against libjpeg-turbo (the turbojpeg crate, built from source: needs cmake and nasm) on
## the synthetic files and on the directories of LAMELLE_JPEG_CORPUS (`:`-separated; real tiles
## are not in the repository), in every format and at every scale, at each ISA cap of ISAS too.
parity:
	cargo test --profile ci -p lamelle-codecs-bench --test parity
	for isa in $(ISAS); do LAMELLE_JPEG_SIMD=$$isa cargo test --profile ci -p lamelle-codecs-bench --test parity; done

## x86-64 without the repository's x86-64-v3 default (.cargo/config.toml).
test-baseline-cpu:
	RUSTFLAGS="-C target-cpu=x86-64" cargo nextest run -p lamelle-jpeg --all-features --no-fail-fast

## The tests on i686 Linux, a 32-bit target (needs gcc-multilib).
test-32bit:
	cargo nextest run -p lamelle-jpeg --target i686-unknown-linux-gnu --all-features --no-fail-fast

## The other targets build: WebAssembly with and without SIMD, Linux and Apple arm64.
check-targets:
	cargo clippy -p lamelle-jpeg --all-features --target wasm32-unknown-unknown -- -D warnings
	RUSTFLAGS="-C target-feature=-simd128" cargo check -p lamelle-jpeg --all-features --target wasm32-unknown-unknown
	cargo clippy -p lamelle-jpeg --all-features --target aarch64-unknown-linux-gnu -- -D warnings
	cargo clippy -p lamelle-jpeg --all-features --target aarch64-apple-darwin -- -D warnings
