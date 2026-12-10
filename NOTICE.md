# Notice

lamelle-codecs holds pure-Rust image decoders for lamelle. This file records where their code
comes from and the licences that come with it.

## lamelle-jpeg

`crates/lamelle-jpeg` starts from the JPEG codec of Bun:

- Origin: [oven-sh/bun](https://github.com/oven-sh/bun), directory `src/jpeg`, at commit
  `95ba213631dd9d9eacc86daafbfc1c9c89872620` ("image: replace libjpeg-turbo with a JPEG codec
  in Rust (#49024)", 2026-11-15). The first commit of this repository imports those files
  unchanged, so that later fixes in Bun can be compared and ported.
- Licence of Bun: MIT. Bun's repository states it in its `LICENSE.md`, which is kept unchanged
  in [licenses/bun-LICENSE.md](licenses/bun-LICENSE.md); the MIT licence text is in
  [licenses/bun-MIT.txt](licenses/bun-MIT.txt).
- Bun's codec derives from libjpeg-turbo 3.2.0
  ([libjpeg-turbo/libjpeg-turbo](https://github.com/libjpeg-turbo/libjpeg-turbo), commit
  `c85e6b905bf237038faa936dab160ebfc5da0344`, which the source comments refer to). It is
  therefore **based in part on the work of the Independent JPEG Group**. libjpeg-turbo is
  covered by the IJG licence, the Modified (3-clause) BSD licence and the zlib licence:
  [licenses/libjpeg-turbo.txt](licenses/libjpeg-turbo.txt). No libjpeg-turbo code is linked.
- Bun runs the codec's transforms and colour conversions in C++ kernels built on Google
  Highway (Apache-2.0). Those kernels are not part of the imported directory and are not used
  here: lamelle-jpeg has its own Rust versions of them.
