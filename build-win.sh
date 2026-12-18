#!/bin/sh
set -eu
cd "$(dirname "$0")"
# Only this build uses rustup. Keep Arch's /usr/bin/cargo and rustc unchanged.
export PATH="$HOME/.cargo/bin:$PATH"
exec rustup run stable cargo build --locked --target x86_64-pc-windows-gnu --release "$@"
