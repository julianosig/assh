#!/bin/sh
# Produces a standalone macOS client with a static Linux x86_64 agent embedded.
set -eu
cd "$(dirname "$0")/.."
rustup target add x86_64-unknown-linux-musl
cargo zigbuild --locked --release --target x86_64-unknown-linux-musl
ASSH_EMBED_LINUX_X86_64=target/x86_64-unknown-linux-musl/release/assh cargo build --locked --release
mkdir -p dist
cp target/release/assh dist/assh-macos-arm64.new
cp target/x86_64-unknown-linux-musl/release/assh dist/assh-linux-x86_64.new
chmod 755 dist/assh-macos-arm64.new dist/assh-linux-x86_64.new
# Replace inodes rather than overwriting a previously executed Mach-O file.
mv -f dist/assh-macos-arm64.new dist/assh-macos-arm64
mv -f dist/assh-linux-x86_64.new dist/assh-linux-x86_64
cd dist
shasum -a 256 assh-macos-arm64 assh-linux-x86_64 > SHA256SUMS
