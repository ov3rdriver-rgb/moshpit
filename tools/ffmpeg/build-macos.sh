#!/usr/bin/env bash
# Build an LGPL ffmpeg + ffprobe for the host Mac (arm64 or x64), with VideoToolbox and a static libvpx.
# Usage: build-macos.sh <out-dir>
set -euo pipefail
OUT="$1"
FFMPEG_TAG=n8.1.3
LIBVPX_TAG=v1.15.2
OPUS_TAG=v1.5.2
WORK="$(mktemp -d)"
PREFIX="$WORK/prefix"
JOBS="$(sysctl -n hw.ncpu)"
trap 'rm -rf "$WORK"' EXIT

cd "$WORK"
git clone --depth 1 --branch "$LIBVPX_TAG" https://chromium.googlesource.com/webm/libvpx libvpx
(cd libvpx && ./configure --prefix="$PREFIX" --disable-examples --disable-unit-tests --disable-docs --enable-vp9-highbitdepth --as=auto && make -j"$JOBS" && make install)

git clone --depth 1 --branch "$OPUS_TAG" https://github.com/xiph/opus opus
(cd opus && ./autogen.sh && ./configure --prefix="$PREFIX" --disable-shared --disable-doc --disable-extra-programs && make -j"$JOBS" && make install)

git clone --depth 1 --branch "$FFMPEG_TAG" https://github.com/FFmpeg/FFmpeg ffmpeg
cd ffmpeg
PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig" ./configure \
  --prefix="$PREFIX" --enable-version3 --disable-gpl --disable-nonfree \
  --disable-debug --disable-doc --disable-ffplay --enable-static --disable-shared \
  --enable-videotoolbox --enable-audiotoolbox --enable-libvpx --enable-libopus \
  --pkg-config-flags=--static --extra-cflags="-I$PREFIX/include" --extra-ldflags="-L$PREFIX/lib"
make -j"$JOBS"

mkdir -p "$OUT"
cp ffmpeg ffprobe "$OUT/"
cp COPYING.LGPLv3 "$OUT/LICENSE.txt"
{ echo "Built from https://github.com/FFmpeg/FFmpeg/tree/$FFMPEG_TAG with libvpx $LIBVPX_TAG and opus $OPUS_TAG"; echo; ./ffmpeg -hide_banner -buildconf; } > "$OUT/BUILD.txt"
echo "ffmpeg ready in $OUT"
