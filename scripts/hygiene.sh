#!/usr/bin/env bash
# Deterministic guard against the leftovers agents tend to leave behind.
# Comments that stay are /// and //! docs, plus // notes that record an
# invariant. Section banners, task markers, commented-out code, and debug
# macros are rejected.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

status=0

report() {
  local label=$1
  local pattern=$2
  local hits
  hits=$(grep -nE "$pattern" -r --include='*.rs' src tests 2>/dev/null || true)
  if [[ -n "$hits" ]]; then
    printf 'hygiene: %s\n%s\n' "$label" "$hits" >&2
    status=1
  fi
}

report "section banners (// ---, // -- name ---)" '^\s*//\s*([-=*]{5,}|[-=*]{2,}.*[-=*]{5,})\s*$'
report "task markers (TODO, FIXME, XXX, HACK)" '^\s*//\s*(TODO|FIXME|XXX|HACK)\b'
report "commented-out code" '^\s*//\s*(let |let mut |fn |pub |if |else |for |while |match |return |use |struct |enum |impl ).*(;|::|=|\{)'
report "dbg!, todo!, or unimplemented!" '\b(dbg!|todo!|unimplemented!)\s*\('

# src/core is pure: no filesystem, environment, process, network, threads,
# clocks, terminal or CLI crates, and no reach back into the impure layers.
# `std::io` and `std::os` are banned too: they can reach the terminal, the
# environment or platform file APIs without naming `std::fs`.
# This is the fast, line-based check. tests/core_purity.rs parses the AST and
# is the authority for the same boundary: multiline use groups, aliases,
# comments and strings.
core_hits=$(grep -nE 'std::(fs|env|process|net|thread|io|os)\b|std::\{[^}]*\b(fs|env|process|net|thread|io|os)\b|SystemTime|Instant::now|(Utc|Local)::now|\b(crossterm|ratatui|clap)::|crate::(store|commands|tui|output|harvest|cli|browser|catalog)\b' -r --include='*.rs' src/core 2>/dev/null || true)
if [[ -n "$core_hits" ]]; then
  printf 'hygiene: src/core must stay pure (no fs, env, process, clock, tui or cli)\n%s\n' "$core_hits" >&2
  status=1
fi

# Tests never read the developer's home directory or real ~/.loom.
test_hits=$(grep -nE 'var(_os)?\("HOME"\)|home_dir\(' -r --include='*.rs' tests src/core 2>/dev/null || true)
if [[ -n "$test_hits" ]]; then
  printf 'hygiene: tests must not read the home directory or the real store\n%s\n' "$test_hits" >&2
  status=1
fi

exit "$status"
