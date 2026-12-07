# AGENTS.md — loom

Rust CLI that owns design systems in a global store (`~/.loom/`) and gates HTML/CSS artifacts against them. User docs: `README.md` (landing page) and `docs/` (reference, published to the GitHub wiki). Agent skills: `skills/`.

## Commands
```bash
cargo build                                    # binary: target/debug/loom
cargo test --locked                            # unit + parity + integration + property tests
cargo fmt --all
cargo clippy --all-targets --locked -- -D warnings
scripts/hygiene.sh                             # banners, task markers, commented-out code, core purity
cargo kani                                     # bounded proofs (CI runs this; local install optional)
pre-commit install                             # once per clone: lint on commit, message on commit-msg, tests on push
pre-commit run --all-files                     # what CI's lint job runs
LOOM_HOME=$(mktemp -d) cargo run -- <args>     # try the CLI without touching the real ~/.loom
```
CI (`.github/workflows/ci.yml`) runs pre-commit, `cargo test --locked` on Linux and macOS, Kani proofs, and the conventional-commit gate on the PR title and every commit. All of it must be green before merge.

## Verification layers
Each layer is deterministic: same input, same verdict, on any machine.

| Layer | Tool | What it guarantees |
|---|---|---|
| Format | `rustfmt.toml`, `cargo fmt --check` | One formatting |
| Lints | `[lints]` in `Cargo.toml`, clippy `-D warnings` | No `unsafe`; no `unwrap`/`expect`/`panic!`/`dbg!`/`todo!` outside tests |
| Hygiene | `scripts/hygiene.sh` | No banners, task markers or commented-out code; `src/core` imports no fs/env/process/clock/tui/cli; tests never read `$HOME` |
| Commits | `scripts/commit-msg.sh` (commit-msg hook + CI `--strict`) | `type(scope)!: subject`, at most 72 characters, no trailing period |
| Unit + integration | `cargo test` | Behaviour; integration tests run in an isolated `LOOM_HOME` |
| Properties | `tests/properties.rs` (proptest, fixed seed, no persistence) | Invariants over generated inputs: round trips, totality, span bounds, determinism |
| Proofs | `#[cfg(kani)] mod proofs` (Kani, CI job) | Exhaustive within a bound, e.g. every accepted name is a safe path segment |

When you add pure logic, add a property for its invariant. When a function guards a path, a parser boundary or an exit code, add a Kani proof as well. Static regexes go through `static_regex!(r"...")`; that is the one allowed `expect`.

## Layout
- `src/core/` is **pure**: no fs, clap, tui or env. Lexer, normalize, conformance (the gate), tokens, components, style guide, gallery, diff.
- `src/commands/<cmd>.rs` holds thin orchestrators, one per subcommand. Shared helpers live in `common.rs`. CLI definitions are in `src/cli.rs`.
- `src/store.rs` handles all `~/.loom` paths and I/O. `src/error.rs` defines error kinds and exit codes. `src/output.rs` prints JSON and human output.
- `templates/` and `harvest/` are embedded with `include_str!`, so a change there needs a rebuild.

## Contracts (don't break)
- Exit codes: 0 ok · 1 violation · 2 usage/config · 3 not found · 4 external tool. Every error carries a `fix` hint.
- `--json` success payloads are stable per command. Failures always use `{"ok":false,"error":{kind,exitCode,message,fix}}`. A shape change is a breaking change, so call it out in the PR.
- Zero repo pollution: loom never writes inside a user's project. All state, including project → system bindings, lives under `$LOOM_HOME` (default `~/.loom`).
- Pages loom generates (style guide, artboard, gallery) must pass strict `loom check`. Chrome literals are declared via the gap manifest (`collect_chrome`). Authored rules apply to system content, not loom chrome.
- YAML schemas use `deny_unknown_fields`, so adding a key means updating the struct, the matching `docs/*.md` and the skills.

## Rules
- Hygiene is enforced. `scripts/hygiene.sh` rejects section-banner comments, `TODO`/`FIXME`/`XXX`/`HACK` comments, commented-out statements, and `dbg!` / `todo!` / `unimplemented!`. `///` and `//!` docs stay, and so does a `//` note that explains why. The crate forbids `unsafe`. `src/core` forbids printing. `rustfmt.toml` locks formatting.
- Tests: integration tests use the `Workspace` helper in `tests/cli_integration.rs` (isolated `LOOM_HOME` + cwd). Never read or write the real `~/.loom` from tests. Property tests use the shared `config()` in `tests/properties.rs` and never a random seed.
- A behaviour change needs an integration test. Pure logic gets unit tests in its `src/core` module.
- A new or changed flag or command needs matching updates to `docs/commands.md` and `skills/loom/SKILL.md`. User-visible changes get a line in `CHANGELOG.md` under `Unreleased`.
- `docs/` is the source of the GitHub wiki. `.github/workflows/wiki.yml` renders it with `scripts/docs-to-wiki.sh` and republishes it on every push to `main`. Never edit the wiki by hand. A new docs page needs an entry in that script's page list, or the render fails.
- Don't add runtime dependencies on network or external tools in tests. `agent-browser` is optional and reported by `loom doctor`.
- Git: branch per change (`feat/…`, `fix/…`, `chore/…`), conventional commits (enforced by `scripts/commit-msg.sh`), PR into `main`. The `main` ruleset requires every CI check and a code-owner review (`.github/CODEOWNERS`); only the owner can bypass it, and only through a PR. A PR may stack on another open PR; say so in its body. Never push to `main` directly or force-push shared branches.
- Don't commit anything from `~/.loom`, or the local-only paths in `.gitignore` (`plans/`, `PLAN.md`, `reports/`, `research_notes/`, `.lavish/`).

## Backlog
`plans/` (local, gitignored) has self-contained task specs. Start at `plans/README.md`.
