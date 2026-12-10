"""Writes bench/corpus.tsv: every file of the benchmark corpora (a directory per corpus) with its
SHA-256, size and the slide it comes from (bench/README.md, "Corpora").

  python3 tools/corpus-manifest.py <corpus dir> > bench/corpus.tsv
"""
import hashlib
import os
import sys

SOURCES = {
    "svs": "aperio/CMU-2.svs level 0 tile",
    "philips": "philips-tiff/Philips-2.tiff level 0 tile",
    "bif": "fmt/bif0.bif level 2 tile",
    "ndpi": "hamamatsu/OS-1.ndpi level 0, 32 restart intervals stacked, SOF height rewritten",
    "rgb/svs": "aperio/CMU-2.svs level 0 tile, Adobe APP14 transform 0 inserted",
    "rgb/philips": "philips-tiff/Philips-2.tiff level 0 tile, Adobe APP14 transform 0 inserted",
    "gray": "philips-tiff/Philips-2.tiff level 0 tile, jpegtran -grayscale (lossless)",
    "progressive": "philips-tiff/Philips-2.tiff level 0 tile, jpegtran -progressive (lossless)",
}

root = sys.argv[1]
print("# file\tsha256\tsize\tsource (a slide of s3://lamelle-ci-assets)")
for corpus in sorted(os.listdir(root)):
    for name in sorted(os.listdir(os.path.join(root, corpus))):
        path = os.path.join(root, corpus, name)
        data = open(path, "rb").read()
        key = corpus if corpus != "rgb" else "rgb/" + name.split("-")[0]
        print("%s/%s\t%s\t%d\t%s" % (corpus, name, hashlib.sha256(data).hexdigest(), len(data), SOURCES[key]))
