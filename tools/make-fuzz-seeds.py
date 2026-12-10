"""Writes the fuzz seeds of lamelle-jpeg from its synthetic test files (up to 64 KiB each), in
the layout of each target (crates/lamelle-jpeg/fuzz/README.md).

  python3 tools/make-fuzz-seeds.py
"""
import os
import struct

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "lamelle-jpeg")
SYNTHETIC = os.path.join(ROOT, "tests", "data", "synthetic")
SEEDS = os.path.join(ROOT, "fuzz", "seeds")


def split_tables(data):
    tables, image, at = bytearray(b"\xff\xd8"), bytearray(b"\xff\xd8"), 2
    while at + 4 <= len(data):
        marker, length = data[at + 1], struct.unpack(">H", data[at + 2:at + 4])[0]
        if marker == 0xDA:
            image += data[at:]
            break
        (tables if marker in (0xC4, 0xDB) else image).extend(data[at:at + 2 + length])
        at += 2 + length
    return bytes(tables + b"\xff\xd9"), bytes(image)


for name in sorted(os.listdir(SYNTHETIC)):
    if not name.endswith(".jpg"):
        continue
    data = open(os.path.join(SYNTHETIC, name), "rb").read()
    if len(data) > 65536 - 8:
        continue
    stem = name[:-4]
    # RGB at full size, and gray at 3/8 with RGB-coded components.
    for mode, suffix in ((0x1C, "rgb"), (0x2A, "gray-3-8")):
        # `differential` takes the seeds of `decode` (same layout).
        open(os.path.join(SEEDS, "decode", "%s-%s" % (stem, suffix)), "wb").write(bytes([mode]) + data)
    tables, image = split_tables(data)
    seed = bytes([0x1C]) + struct.pack("<H", len(tables)) + tables + image
    open(os.path.join(SEEDS, "tables", stem), "wb").write(seed)
