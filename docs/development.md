# Development

loom is a single Rust binary with a pure core and a deterministic verification loop. This page is the reference for building and changing it; [`AGENTS.md`](../AGENTS.md) is the short contract an agent reads first.

## Quick start

```bash
cargo build                                    # target/debug/loom
scripts/verify.sh                              # fmt-check + clippy + hygiene + tests
pre-commit install                             # once per clone: lint on commit, message on commit-msg, tests on push
pre-commit run --all-files                     # what CI's lint job runs
LOOM_HOME=$(mktemp -d) cargo run -- <args>     # try the CLI without touching the real ~/.loom
cargo kani                                     # bounded proofs; CI runs this, local install optional
```

`scripts/verify.sh` is the one command to run before calling a change done. It stops at the first failure, so fix that and run it again. The individual commands are below when you need to isolate a layer.

## The layers

| Layer | What it checks | Where | Command |
|---|---|---|---|
| Shape | Pure core; enums instead of flag soup; `deny_unknown_fields`; validated path names | `src/core/`, `src/config/schema.rs` | `cargo clippy`, `scripts/hygiene.sh` |
| Static | Formatting, lints, comment hygiene, core purity, shell/YAML/TOML syntax | `rustfmt.toml`, `Cargo.toml`, `scripts/hygiene.sh`, `tests/core_purity.rs` | `pre-commit run --all-files`, `cargo test` |
| Tests | Behaviour on examples: unit, CLI, pipeline parity, properties, TUI | `src/**`, `tests/` | `cargo test --locked` |
| Formal | Exhaustive truth within a bound: accepted names are safe paths, kinds round-trip | `#[cfg(kani)] mod proofs` | `cargo kani` |
| Runtime | Exit codes, one JSON envelope, `loom doctor`, the strict self-gate, release smoke test | `src/error.rs`, `src/output.rs`, CI `build` | `cargo test`, CI |
| Feedback | One-pass script, hooks, CI matrix, `--locked`, isolated `LOOM_HOME`, fixed seeds | `scripts/`, `.github/workflows/` | `scripts/verify.sh` |
| Judgment | Contracts and conventions no tool can decide | `AGENTS.md`, `skills/`, PR template | review |

The test suite is 442 tests and takes about 16 seconds warm on a desktop machine. Keep it fast: a slow suite stops being a feedback loop.

## Test map

| File | Tests | Covers |
|---|---|---|
| `src/**` modules | 321 | Unit behaviour beside the code: lexer, normalize, conformance (including the 34-case Python parity table), tokens, token index, DESIGN.md, components, style guide, gallery, diff, store, config, TUI |
| `tests/cli_integration.rs` | 59 | The compiled binary end to end: every command, the DESIGN.md spec's own examples, the `--json` envelope, exit codes and streams, sidecars, the menu, CI's release smoke sequence, a fake `agent-browser` |
| `tests/core_parity.rs` | 22 | The pipeline oracle: harvest → aggregate → tokens → style guide → strict check, and code → artboard → check. Loom's own generated HTML must pass loom's own gate, and the skill's example artboard must match the starter system |
| `tests/core_purity.rs` | 1 | Structural purity: parses every `src/core` file with `syn`, flattens multiline `use` groups, ignores comments and strings, and rejects impure paths |
| `tests/properties.rs` | 39 | Invariants over generated input: round trips (including DESIGN.md import and export), merges that keep every reference, totality, span bounds, path safety, rename reversibility, deterministic checks, fuzzy ordering, the token index, recipe levels |
| `src/tui/app.rs` | — | Model-based proptest: no key sequence can push the cursor or category out of range, and every `Open` names a visible entry |
| `src/tui/ui.rs` | — | One committed `insta` snapshot of the menu frame |

Integration tests use the `Workspace` helper: a temporary home, a temporary working directory, `LOOM_HOME` pointed at the temp home, `LOOM_SYSTEM` removed, and a 30-second timeout on every command (override it with `.timeout(...)` on one command when needed). No test reads or writes the real `~/.loom`, `$HOME` or the network. The relative-age unit tests call `Utc::now()` only to build fixed offsets; nothing asserts an absolute time, sleeps or retries.

## Adding a check

- **Pure logic or a parser invariant** — a unit test in its `src/core` module, plus a property in `tests/properties.rs` for the invariant that must hold on every input.
- **A path or a compact parser boundary where a bounded proof is practical** — also a Kani proof in the same module. `kani::any()` plus an assumption; keep the unwind bound tight and assert the safety property, not the implementation. An exit code is covered by an integration test, not a proof.
- **CLI behaviour, a flag, a JSON payload or an error** — an integration test in `tests/cli_integration.rs` via `Workspace`. Assert the exit code and the envelope, not just the human text.
- **Generated HTML or gate interaction** — a strict-clean case in `tests/core_parity.rs`; the assertion is that `check_artifact_strict` reports no violations.
- **TUI layout** — an `insta` snapshot. **TUI state** — extend the key-sequence proptest.
- **A regression** — the failing test first, then the fix.
- **Docs, a skill or a flag name** — update them in the same PR; no test can infer intent.

Static regexes go through `static_regex!(r"...")`. That tightens the one allowed `expect` to literal patterns that every reaching test compiles.

## Determinism

- Property tests use the shared `config()` in `tests/properties.rs`: 512 cases, fixed seed `0x100e`, `failure_persistence: None`. A failure reproduces exactly on any machine.
- The TUI proptest uses its own fixed seed (256 cases); everything else is deterministic by construction.
- No sleeps, retries, network calls or real external tools in tests. `agent-browser` is faked with a shell stub; the relative-age tests read `Utc::now()` only to subtract fixed offsets.
- Snapshots are committed. `cargo insta test --accept` only after reading the diff; never blanket-accept.
- CI uses `--locked`, and `Cargo.lock` is committed. There is no pinned `rust-toolchain.toml`; CI tracks stable.

## CI

`.github/workflows/ci.yml` runs:

| Job | What it does |
|---|---|
| `lint` | `pre-commit run --all-files`: fmt, clippy `-D warnings`, hygiene, shellcheck, YAML/TOML checks |
| `test` | `cargo test --locked` on Ubuntu and macOS |
| `build` | Release build on Linux, macOS and Windows, then a smoke test of the binary: `--version`, `doctor`, `init`, `new`, `check`, `extract --print-harvester` |
| `install` | `install.sh` into a scratch `HOME`, then checks the binary and both skill paths |
| `commits` | The PR title and every commit through `scripts/commit-msg.sh --strict` |
| `proofs` | Kani proofs via `model-checking/kani-github-action` |

`.github/workflows/wiki.yml` renders `docs/` on PRs and publishes it to the wiki on `main`. All checks must be green before merge; the ruleset also requires a code-owner review.

## Optional deep checks

These are deliberately not PR gates. Reach for them when the question is bigger than one change.

```bash
cargo mutants --in-place --file src/core/conformance.rs   # mutation testing, scoped
cargo llvm-cov --html                                     # coverage, to find unexercised branches
cargo deny check                                          # advisories, licences, bans, sources
cargo machete                                             # unused dependencies
cargo tree -d                                             # duplicate versions
cargo nextest run                                         # faster runner, process-per-test
```

- **Mutation testing** asks whether the tests would catch a bug. Scope it to `src/core`, run it monthly or before a release, and treat surviving mutants as questions, not failures: some are equivalent mutants.
- **Coverage** finds branches no test reaches. Do not gate on the percentage; integration-heavy suites score badly on line coverage while catching more real bugs.
- **Supply chain**: `cargo-deny` is the recommended single policy (advisories, licences, duplicate bans, sources). It is not wired in yet. Until it is, `cargo tree -d` and `cargo machete` catch the cheap problems; an unused dependency was removed this way.
- **Nextest** is a drop-in runner with process isolation and retries. It does not run doctests, so keep `cargo test --doc` if that changes.

Kani, mutation testing and fuzzing need extra toolchains. Do not make them prerequisites for a normal contributor.

## Not used, deliberately

- **TLA+, Lean/Coq, Z3, Verus, Prusti, Creusot.** No distributed protocol or mathematical kernel. Kani covers the one invariant where exhaustive truth matters; the rest is deterministic parsing, where tests and properties are cheaper and stronger.
- **Fuzzing.** The lexers are total by property test. Add a `cargo-fuzz` target only after a crash escapes, and give it a differential oracle.
- **Coverage gates.** They reward tests that execute, not tests that assert.
- **Tracing, metrics, canaries, feature flags.** A local CLI has no service runtime. The observable contract is exit codes, `--json` and `loom doctor`.
- **Codemod frameworks.** There is no repeated structural migration at this size. Use `cargo fix`, `cargo clippy --fix` or a rust-analyzer rename; never a find-and-replace on Rust syntax.
- **Newtypes for slugs and artifact names.** The validators plus Kani are the boundary today. A `Slug`/`ArtifactName` newtype is a known refactor, not a prerequisite.
- **A separate `loom-core` crate.** It would stop `src/core` importing `clap`/`ratatui`/`store`, but not `std::fs`, and it costs a workspace migration. The hygiene guard is enough for now.

## The purity contract

`src/core/` is the gate and the renderers; it must stay pure so the verdict is the same on every machine.

- It may use pure std facilities such as `std::cmp`, `std::collections`, `std::fmt`, `std::mem`, `std::sync` (a `OnceLock` for static regexes), plus `regex`, `serde`, and `crate::config` (the pure schema).
- It may not use `std::fs`, `std::env`, `std::process`, `std::net`, `std::thread`, `std::io`, `std::os`, `SystemTime`, `Instant::now`, `Utc::now`/`Local::now`, `crossterm`/`ratatui`/`clap`, or reach back into `crate::store`, `commands`, `tui`, `output`, `harvest`, `cli`, `browser` or `catalog`.
- It may not print; `src/core/mod.rs` denies `print_stdout` and `print_stderr`.
- `scripts/hygiene.sh` enforces the import list with a fast, line-based regex. `tests/core_purity.rs` is the structural guard: it parses the AST, flattens multiline `use` groups, rejects risky globs, aliases, `extern crate` renames, `#[path]`/`#[cfg_attr]` modules and `include!`, and ignores comments and strings. Macro token streams are otherwise opaque to it, so the regex and review remain part of the boundary. If you add a new impure module, add it to both in the same PR.

## Docs and skills

`docs/` is the source of the GitHub wiki; never edit the wiki by hand. A new page needs an entry in `scripts/docs-to-wiki.sh`'s page list, or the render fails.

A new or changed flag, command, or YAML key needs matching updates to `docs/commands.md` (and `docs/rules.md` or `docs/components.md` where relevant), `skills/loom/SKILL.md`, and `CHANGELOG.md` under `Unreleased`. The PR template reminds you.

## Troubleshooting

- **`cargo kani` is not found** — expected locally. CI runs the proofs; install Kani only if you are changing a proof.
- **An `insta` snapshot fails** — run `cargo insta test --review`, read the diff, then accept. A snapshot change is a behaviour change; say so in the PR.
- **A test touched the real store** — it must not. Use `Workspace`; the hygiene script rejects `$HOME` reads in tests.
- **A JSON payload changed** — that is a breaking contract change. Update the integration test and call it out in the PR.
