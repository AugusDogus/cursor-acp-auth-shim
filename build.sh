#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mkdir -p "$repo_dir/dist"

case "$(uname -m)" in
  x86_64)
    c_target="x86_64-linux-musl"
    rust_target="x86_64-unknown-linux-musl"
    ;;
  aarch64 | arm64)
    c_target="aarch64-linux-musl"
    rust_target="aarch64-unknown-linux-musl"
    ;;
  *)
    printf 'Unsupported C target architecture: %s\n' "$(uname -m)" >&2
    exit 1
    ;;
esac

zig cc \
  -target "$c_target" \
  -O3 \
  -flto \
  -DNDEBUG \
  -std=c17 \
  -Wall \
  -Wextra \
  -Werror \
  "$repo_dir/c/main.c" \
  -s \
  -o "$repo_dir/dist/cursor-acp-auth-shim-c"

cargo build \
  --release \
  --target "$rust_target" \
  --manifest-path "$repo_dir/Cargo.toml"
cp "$repo_dir/target/$rust_target/release/cursor-acp-auth-shim-rust" \
  "$repo_dir/dist/cursor-acp-auth-shim-rust"

(
  cd "$repo_dir/go"
  go build \
    -trimpath \
    -ldflags="-s -w" \
    -o "$repo_dir/dist/cursor-acp-auth-shim-go" \
    .
)

bun build \
  --compile \
  "$repo_dir/bun/main.ts" \
  --outfile "$repo_dir/dist/cursor-acp-auth-shim-bun"
