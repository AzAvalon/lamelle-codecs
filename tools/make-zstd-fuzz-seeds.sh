#!/bin/bash
# The seeds of the fuzz targets of lamelle-zstd (crates/lamelle-zstd/fuzz/seeds/decode, which the
# differential target takes too): frames of the zstd CLI at several levels, windows and block
# sizes, with and without content size and checksum, Bun's fixtures, and a few contents for the
# differential target to compress. Each behind a mode byte (lamelle_zstd::fuzzing::Mode).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$root/crates/lamelle-zstd/fuzz/seeds/decode
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rm -f "$out"/*
mkdir -p "$out"

# contents: text, 16-bit samples, noise, runs, all of them
python3 -I - "$work" <<'PY'
import os, random, struct, sys
random.seed(1)
d = sys.argv[1]
words = [bytes(random.choice(b"abcdefghij") for _ in range(random.randint(2, 9))) for _ in range(40)]
text = b" ".join(random.choice(words) for _ in range(3000))[:12000]
gray = b"".join(struct.pack("<H", (x % 64) * 37 + (x // 64) * 11 + random.randint(0, 20)) for x in range(6000))
noise = bytes(random.getrandbits(8) for _ in range(5000))
runs = b"".join(bytes([random.randint(0, 3)]) * random.randint(1, 900) for _ in range(30))[:9000]
for name, data in [("text", text), ("gray", gray), ("noise", noise), ("runs", runs), ("mixed", text[:3000] + noise[:2000] + runs[:3000] + gray[:4000])]:
    open(os.path.join(d, name), "wb").write(data)
PY

seed() { # seed NAME MODE FILE
  { printf "\\x$(printf %02x "$2")"; cat "$3"; } > "$out/$1"
}
for content in text gray noise runs mixed; do
  for opts in "-1" "-3 --no-check" "-9 --no-content-size" "-19" "--fast=5" "-3 -B1024" "-6 --zstd=wlog=10" "-12 --zstd=wlog=17,clog=12" ; do
    name=$content$(echo "$opts" | tr -c 'a-z0-9' '_')
    zstd -q -c $opts "$work/$content" > "$work/frame"
    seed "$name" 0 "$work/frame"
  done
done
# a mode of each kind on one frame: prefix, no checksum, half the output, small outputs
zstd -q -c -3 "$work/mixed" > "$work/frame"
for mode in 1 2 4 5 9 0x31 0x83 0xff; do seed "mixed_mode_$mode" $((mode)) "$work/frame"; done
# frames after frames, and a skippable frame
{ zstd -q -c -1 "$work/text"; printf '\x50\x2a\x4d\x18\x03\x00\x00\x00abc'; zstd -q -c --no-check -5 "$work/runs"; } > "$work/frame"
seed frames 0 "$work/frame"
for fixture in generated literals small-window; do
  seed "bun_$fixture" 0 "$root/crates/lamelle-zstd/tests/fixtures/$fixture.zst"
done
# for the differential target: a content to compress (0xF0 and more: flags, then settings)
for flags in 0xF0 0xF3 0xF6 0xF9 0xFF; do
  { printf "\\x00\\x$(printf %02x $((flags)))\\x$(printf %02x $((flags * 7 % 256)))"; head -c 4000 "$work/mixed"; } > "$out/compress_$flags"
done
ls "$out" | wc -l
