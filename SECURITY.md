# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately, through GitHub: **Security → Report a vulnerability**
on [AzAvalon/lamelle-codecs](https://github.com/AzAvalon/lamelle-codecs/security/advisories/new), or by e-mail
to [hicham.azimani1@gmail.com](mailto:hicham.azimani1@gmail.com). Do not open a public issue.

Include what you can: the decoder and API involved, a minimal input, what happens (crash,
memory or CPU use, out-of-bounds access) and the version or commit.

## Supported versions

Fixes go to the latest release and `develop`. There are no long-term branches.

## Scope

The decoders read data that may be untrusted. In scope:

- crafted data making a decoder panic, crash the process, read or write out of bounds, or
  allocate or compute far beyond what the size of its input justifies;
- memory unsafety in the vector kernels (the only code allowed to use `unsafe`).

The fuzz targets (`crates/lamelle-jpeg/fuzz/`) are the place to start reproducing an issue.
