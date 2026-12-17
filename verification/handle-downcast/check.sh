#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../.."
proof=verification/handle-downcast
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Expand the typed-array macro with the same features as the checked crate.
RUSTC_BOOTSTRAP=neon cargo +1.100.0 rustc --locked -p neon --features napi-latest \
    --lib -- -Zunpretty=expanded > "$work/neon.rs"
cargo +1.100.0 run --quiet --locked --manifest-path "$proof/Cargo.toml" \
    < "$work/neon.rs" > "$work/downcast.rs"
if ! verus --edition 2021 --crate-type lib "$work/downcast.rs"; then
    trap - EXIT
    echo "Generated verifier input is in $work/downcast.rs" >&2
    exit 1
fi
