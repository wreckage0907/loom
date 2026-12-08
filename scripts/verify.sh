#!/usr/bin/env bash
# One deterministic verification pass: the same checks CI's lint and test jobs run.
# Kani proofs are CI-only, because `cargo kani` needs its own toolchain.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
scripts/hygiene.sh
cargo test --locked

printf 'verify: ok\n'
