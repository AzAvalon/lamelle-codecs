#!/bin/sh
# Builds jxrlib-bench, bench-jxr's external jxrlib decoder, from a jxrlib source tree
# (https://github.com/4creators/jxrlib, or a vendored copy of it): build.sh <jxrlib dir> <out>.
# -O2 and the target CPU of the run, as lamelle's other C references are built.
set -eu
src=$(cd "$1" && pwd); out=$2; here=$(cd "$(dirname "$0")" && pwd)
march=${MARCH:--march=native}
flags="-std=gnu99 -O2 $march -w -D__ANSI__ -DDISABLE_PERF_MEASUREMENT -Wno-incompatible-pointer-types -Wno-int-conversion -Wno-implicit-function-declaration"
inc="-I$src -I$src/common/include -I$src/image/sys -I$src/jxrgluelib -I$src/jxrtestlib"
mkdir -p "$out/obj"
for c in "$src"/image/sys/*.c "$src"/image/decode/*.c "$src"/image/encode/*.c "$src"/jxrgluelib/*.c; do
  cc $flags $inc -c "$c" -o "$out/obj/$(basename "$c" .c).o"
done
rm -f "$out/libjxr.a"
ar rcs "$out/libjxr.a" "$out"/obj/*.o
cc $flags $inc "$here/jxrlib-bench.c" "$out/libjxr.a" -lm -o "$out/jxrlib-bench"
echo "$out/jxrlib-bench"
