# Makes the fixtures of tests/data/ with jxrlib's JxrEncApp, and their goldens with jxrlib's
# decoder (`jxrlib-bench -fnv`, bench/jxrlib/): python3 -I make.py <JxrEncApp> <jxrlib-bench> <out>
# The source picture is synthetic (gradients and noise), 56 x 40 pixels: not a whole number of
# macroblocks, so the margins are exercised; 16-bit samples use all 16 bits.
# The fixtures stay below 300 KB in all: fewer variants of the formats of more bits.
import os, struct, subprocess, sys

enc, ref, out = sys.argv[1], sys.argv[2], sys.argv[3]
W, H = 56, 40
os.makedirs(out, exist_ok=True)
tmp = os.path.join(out, 'src')
os.makedirs(tmp, exist_ok=True)


def sample(x, y, c, bits):
    # a smooth part, an edge and some noise, different in each channel
    v = (x * 7 + y * 5 + c * 50) % 256 if x < 32 else (255 if (x // 4 + y // 4) % 2 else 20)
    v = (v + (x * 31 + y * 17 + c * 13) * 2654435761 % 23) % 256
    return v if bits == 8 else (v << 8) | ((x * 4 + y * 3 + c * 37) & 255)


def tiff(path, spp, bits):
    pix = b''.join(struct.pack('<' + ('B' if bits == 8 else 'H'), sample(x, y, c, bits))
                   for y in range(H) for x in range(W) for c in range(spp))
    ents = [(256, 3, 1, W), (257, 3, 1, H), (258, 3, spp, None), (259, 3, 1, 1),
            (262, 3, 1, 2 if spp >= 3 else 1), (273, 4, 1, None), (277, 3, 1, spp), (278, 3, 1, H),
            (279, 4, 1, len(pix)), (284, 3, 1, 1)] + ([(338, 3, 1, 2)] if spp in (2, 4) else [])
    ifd_size = 2 + 12 * len(ents) + 4
    bps_off = 8 + ifd_size
    data_off = bps_off + 8
    ifd = struct.pack('<H', len(ents))
    for tag, typ, cnt, val in ents:
        if tag == 258:
            v = struct.pack('<I', bps_off) if spp > 2 else struct.pack('<HH', bits, bits if spp == 2 else 0)
        elif tag == 273:
            v = struct.pack('<I', data_off)
        elif typ == 3:
            v = struct.pack('<HH', val, 0)
        else:
            v = struct.pack('<I', val)
        ifd += struct.pack('<HHI', tag, typ, cnt) + v
    ifd += b'\0\0\0\0'
    open(path, 'wb').write(b'II*\0' + struct.pack('<I', 8) + ifd + struct.pack('<HHHH', bits, bits, bits, bits) + pix)


def bmp(path, channels):
    row = (W * channels + 3) & ~3
    pix = b''.join(bytes(sample(x, y, c, 8) for x in range(W) for c in range(channels)).ljust(row, b'\0')
                   for y in reversed(range(H)))
    head = struct.pack('<2sIHHI', b'BM', 54 + len(pix), 0, 0, 54)
    info = struct.pack('<IiiHHIIiiII', 40, W, H, 1, channels * 8, 0, len(pix), 2835, 2835, 0, 0)
    open(path, 'wb').write(head + info + pix)


bmp(f'{tmp}/bgr24.bmp', 3)
bmp(f'{tmp}/bgra32.bmp', 4)
tiff(f'{tmp}/gray8.tif', 1, 8)
tiff(f'{tmp}/gray16.tif', 1, 16)
tiff(f'{tmp}/rgb48.tif', 3, 16)
tiff(f'{tmp}/rgba64.tif', 4, 16)
# name: (source, JxrEncApp format, alpha mode or None)
formats = {'bgr24': ('bgr24.bmp', 0, None), 'gray8': ('gray8.tif', 2, None),
           'gray16': ('gray16.tif', 3, None), 'rgb48': ('rgb48.tif', 10, None),
           'bgra32p': ('bgra32.bmp', 22, 2), 'bgra32i': ('bgra32.bmp', 22, 3),
           'rgba64p': ('rgba64.tif', 23, 2)}
variants = {'o0': ['-l', '0'], 'o1': ['-l', '1'], 'o2': ['-l', '2'], 'spatial': ['-l', '1', '-f'],
            'tiled': ['-l', '1', '-U', '2', '2'], 'tiled-spatial': ['-l', '2', '-U', '2', '2', '-f'],
            'lossless': ['-q', '1.0', '-l', '1']}
chroma = {'420': ['-d', '1', '-l', '2'], '422': ['-d', '2', '-l', '1'], 'yonly': ['-d', '0', '-l', '1']}
made = []
for name, (src, fmt, alpha) in formats.items():
    extra = chroma if name in ('bgr24', 'bgra32p') else {}
    # every variant for the 8-bit formats, a few for the others
    kept = variants if name in ('bgr24', 'gray8') else {
        k: v for k, v in variants.items()
        if k in (('o2', 'tiled') if name in ('rgba64p', 'bgra32i') else ('o2', 'spatial', 'tiled'))}
    for variant, args in list(kept.items()) + list(extra.items()):
        path = f'{out}/{name}-{variant}.jxr'
        cmd = [enc, '-i', f'{tmp}/{src}', '-o', path, '-c', str(fmt)] + args
        if '-q' not in args:
            cmd += ['-q', '0.8']
        if alpha:
            cmd += ['-a', str(alpha)]
        if subprocess.run(cmd, capture_output=True).returncode == 0 and os.path.getsize(path) > 0:
            made.append(path)
        else:
            print('FAIL', ' '.join(cmd))
with open(f'{out}/golden.tsv', 'w') as golden:
    golden.write('# file\tscale\tfnv1a64 of jxrlib\'s pixels (PKImageDecode::Copy, the native format)\n')
    for path in made:
        h = subprocess.run([ref, '-fnv', '-scale', '1', path], capture_output=True, text=True).stdout.strip()
        golden.write(f'{os.path.basename(path)}\t1\t{h}\n')
for f in os.listdir(tmp):
    os.remove(f'{tmp}/{f}')
os.rmdir(tmp)
print(len(made), 'files')
