#!/bin/sh
# Everything that must pass before a commit. ./check.sh, then git commit.
set -e
cargo fmt --check
cargo clippy -q --all-targets -- -D warnings
cargo test -q
