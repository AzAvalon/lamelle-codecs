# Contributing to lamelle-codecs

Thank you for helping. Bug reports, files that a decoder reads wrongly, and fixes are all
welcome. Security issues: do not open a public issue, see [SECURITY.md](SECURITY.md).

## What you need

- Rust: `rust-toolchain.toml` pins the stable version (rustup installs it on the first build).
- [cargo-nextest](https://nexte.st) for the tests, and [cargo-hack](https://github.com/taiki-e/cargo-hack)
  for `make hack`, [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) for `make audit`.
- For the parity tests and the benchmark: `cmake` and `nasm`, which build libjpeg-turbo for the
  `turbojpeg` crate. libjpeg-turbo is a development dependency only: no C is built into the
  decoders.
- For fuzzing: a nightly toolchain and cargo-fuzz.

## Build and test

Every task, in CI too, is a `make` target; the comment above each target in the `Makefile` says
what it does.

```sh
make lint          # rustfmt, clippy on every feature set, rustdoc
make static        # lint, hack and check-targets: the CI's static job
make test          # unit, parity and golden tests, then the doc tests
make pre-commit    # the commit hooks on the whole tree
make lint-bench    # clippy on the bench crate
```

The crate targets work on every crate of `crates/`; `CRATES` narrows them, as CI does for a pull
request (only the crates it touches, `.github/scripts/changed_crates.py`):

```sh
make test CRATES=lamelle-jpeg
```

## Rules the code follows

- **Untrusted input.** Sizes, offsets and counts read from a file are checked before any
  arithmetic or allocation, and no input may panic. `unsafe` is only in the `simd` module of a
  crate (the vector kernels, feature `simd`), where each block says why it is sound; without the
  feature, the crate forbids it.
- **Pixels.** A decoder gives the bytes of its reference library (libjpeg-turbo for JPEG). A
  change of pixels is a bug, unless it is opt-in.
- **Dependencies.** Edition 2024, MSRV in `Cargo.toml`, stable Rust. Requirements at the major
  version (`"1"`, `"0.5"`), without default features. New features are opt-in.
- **Style.** One concept per file; a `mod.rs` holds modules and re-exports only. `use` imports
  rather than long paths. Comments and docs in plain sentences.

## Commits and pull requests

- Branch from `develop` and open the pull request against `develop`.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org).

## License

lamelle-codecs is licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or
the [MIT license](LICENSE-MIT) at your option. Unless you explicitly state otherwise, any
contribution intentionally submitted for inclusion by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or conditions.
