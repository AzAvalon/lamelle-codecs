# lamelle-jpeg

A JPEG decoder in safe Rust that gives the same pixels as libjpeg-turbo, byte for byte. It is
built for the tiles of whole-slide images.

It derives from Bun's JPEG codec, which derives from libjpeg-turbo, and is therefore based in
part on the work of the Independent JPEG Group. See [NOTICE.md](NOTICE.md).
