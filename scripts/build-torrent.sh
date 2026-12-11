#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
project_root="$PWD"
export CC_armv7_unknown_linux_musleabihf="$project_root/scripts/arm-musl-cc"
export AR_armv7_unknown_linux_musleabihf="$project_root/scripts/arm-musl-ar"
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-C target-feature=+crt-static"
export ZIG_GLOBAL_CACHE_DIR="$project_root/torrent/target/zig-cache"
export CARGO_TARGET_DIR="$project_root/torrent/target"
atomic_dir="${STREAMLITE_ARM_LIB_DIR:-}"
if [[ -z "$atomic_dir" ]] && command -v arm-linux-gnueabihf-gcc >/dev/null; then
  atomic_dir="$(dirname "$(arm-linux-gnueabihf-gcc -print-file-name=libatomic.a)")"
fi
if [[ -z "$atomic_dir" || ! -f "$atomic_dir/libatomic.a" ]]; then
  echo 'Install the ARM hard-float GCC cross toolchain or set STREAMLITE_ARM_LIB_DIR to the directory containing libatomic.a.' >&2
  exit 1
fi
cargo rustc --locked --release --manifest-path torrent/Cargo.toml \
  --target armv7-unknown-linux-musleabihf -- -L "native=$atomic_dir"
