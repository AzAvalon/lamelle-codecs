/* jxrlib as an external decoder of bench-jxr (bench/src/bin/bench-jxr.rs).
 *   jxrlib-bench -reps <n> [-scale 1|4|16] <files>  prints median_ms=<ms> of a pass over the files
 *                                                   after two warm-up passes
 *   jxrlib-bench -fnv [-scale 1|4|16] <files>       prints the FNV-1a 64 of each file's pixels
 * Pixels: PKImageDecode::Copy in the image's own pixel format (8-bit colour B, G, R; 16-bit
 * colour R, G, B little-endian; alpha too, as JxrDecApp gives it), from memory; a reduced scale through cThumbnailWidth/Height. */
#include <JXRGlue.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static double now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

static int decode(U8 *data, size_t n, int scale, U8 **out, size_t *cap, size_t *len) {
  struct WMPStream *s = NULL;
  PKImageDecode *d = NULL;
  if (CreateWS_Memory(&s, data, n)) return 1;
  if (PKImageDecode_Create_WMP(&d)) { s->Close(&s); return 2; }
  if (d->Initialize(d, s)) { d->Release(&d); s->Close(&s); return 3; }
  I32 w, h;
  d->GetSize(d, &w, &h);
  if (scale > 1) {
    d->WMP.wmiI.cThumbnailWidth = (d->WMP.wmiI.cWidth + scale - 1) / scale;
    d->WMP.wmiI.cThumbnailHeight = (d->WMP.wmiI.cHeight + scale - 1) / scale;
    w = (I32)d->WMP.wmiI.cThumbnailWidth;
    h = (I32)d->WMP.wmiI.cThumbnailHeight;
  } else {
    d->WMP.wmiI.cThumbnailWidth = d->WMP.wmiI.cWidth;
    d->WMP.wmiI.cThumbnailHeight = d->WMP.wmiI.cHeight;
  }
  d->WMP.wmiI.cROILeftX = 0;
  d->WMP.wmiI.cROITopY = 0;
  d->WMP.wmiI.cROIWidth = w;
  d->WMP.wmiI.cROIHeight = h;
  PKPixelInfo pi;
  PKPixelFormatGUID pf;
  d->GetPixelFormat(d, &pf);
  pi.pGUIDPixFmt = &pf;
  PixelFormatLookup(&pi, LOOKUP_FORWARD);
  /* image and alpha, as JxrDecApp decodes a format with alpha by default */
  d->WMP.wmiSCP.uAlphaMode = (pi.grBit & PK_pixfmtHasAlpha) ? 2 : 0;
  size_t stride = ((size_t)w * pi.cbitUnit + 7) / 8, need = stride * (size_t)h;
  if (*cap < need) { free(*out); *out = malloc(need); *cap = need; }
  PKRect r = {0, 0, w, h};
  ERR e = d->Copy(d, &r, *out, (U32)stride);
  d->Release(&d);
  s->Close(&s);
  *len = need;
  return e ? 4 : 0;
}

static int cmp(const void *a, const void *b) {
  double x = *(const double *)a, y = *(const double *)b;
  return (x > y) - (x < y);
}

int main(int argc, char **argv) {
  int reps = 0, fnv = 0, scale = 1, i = 1;
  for (; i < argc && argv[i][0] == '-'; i++) {
    if (!strcmp(argv[i], "-reps") && i + 1 < argc) reps = atoi(argv[++i]);
    else if (!strcmp(argv[i], "-fnv")) fnv = 1;
    else if (!strcmp(argv[i], "-scale") && i + 1 < argc) scale = atoi(argv[++i]);
  }
  int files = argc - i;
  U8 **data = calloc(files, sizeof *data);
  size_t *size = calloc(files, sizeof *size);
  for (int k = 0; k < files; k++) {
    FILE *f = fopen(argv[i + k], "rb");
    if (!f) { fprintf(stderr, "%s: cannot open\n", argv[i + k]); return 1; }
    fseek(f, 0, SEEK_END);
    size[k] = (size_t)ftell(f);
    rewind(f);
    data[k] = malloc(size[k]);
    if (fread(data[k], 1, size[k], f) != size[k]) return 1;
    fclose(f);
  }
  U8 *out = NULL;
  size_t cap = 0, len = 0;
  if (fnv) {
    for (int k = 0; k < files; k++) {
      unsigned long long h = 1469598103934665603ULL;
      if (!decode(data[k], size[k], scale, &out, &cap, &len))
        for (size_t b = 0; b < len; b++) h = (h ^ out[b]) * 0x100000001b3ULL;
      else h = 0;
      printf("%016llx\n", h);
    }
    return 0;
  }
  double *times = calloc(reps > 0 ? reps : 1, sizeof *times);
  for (int pass = -2; pass < reps; pass++) {
    double t = now();
    for (int k = 0; k < files; k++)
      if (decode(data[k], size[k], scale, &out, &cap, &len)) { fprintf(stderr, "%s: error\n", argv[i + k]); return 1; }
    if (pass >= 0) times[pass] = now() - t;
  }
  qsort(times, reps, sizeof *times, cmp);
  printf("median_ms=%f\n", reps > 0 ? times[reps / 2] : 0.0);
  return 0;
}
