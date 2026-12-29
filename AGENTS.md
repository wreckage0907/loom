# AGENTS.md — loom

Rust CLI that owns design systems in a global store (`~/.loom/`) and gates HTML/CSS artifacts against them. User docs: `README.md` (landing page) and `docs/` (reference, published to the GitHub wiki). Agent skills: `skills/`.

## Commands
```bash
cargo build                                    # binary: target/debug/loom
scripts/verify.sh                              # one pass: fmt-check + clippy + hygiene + tests
cargo test --locked                            # 395 tests: unit + integration + parity + properties (~16s warm)
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
scripts/hygiene.sh                             # banners, task markers, commented-out code, core purity
cargo kani                                     # 4 bounded proofs (CI runs this; local install optional)
pre-commit install                             # once per clone: lint on commit, message on commit-msg, tests on push
pre-commit run --all-files                     # what CI's lint job runs
cargo insta test --accept                      # only after reviewing a TUI snapshot diff
cargo mutants --in-place --file <path>         # optional deep check; never a PR gate
LOOM_HOME=$(mktemp -d) cargo run -- <args>     # try the CLI without touching the real ~/.loom
```
CI (`.github/workflows/ci.yml`) runs pre-commit, `cargo test --locked` on Linux and macOS, a release build plus smoke test on Linux/macOS/Windows, `install.sh`, Kani proofs, and the conventional-commit gate on the PR title and every commit. All of it must be green before merge.

## Verification layers
Each layer is deterministic: same input, same verdict, on any machine. The deep reference is [`docs/development.md`](docs/development.md).

| Layer | Mechanism | Run it with |
|---|---|---|
| Shape | pure core; data-carrying enums (`Kind`, `TokenTheme`, `NameProblem`); `deny_unknown_fields`; validated names | `cargo clippy`, `scripts/hygiene.sh` |
| Static | `rustfmt.toml`; clippy denies (`unsafe`, `unwrap`, `expect`, `panic`, `dbg!`, `todo!`); hygiene; `tests/core_purity.rs` AST guard; shellcheck; YAML/TOML checks | `pre-commit run --all-files`, `cargo test` |
| Tests | 395: unit (300, including TUI tests, snapshot and the 34-case Python table), CLI integration (43), core parity (19), proptest (32), core purity AST (1) | `cargo test --locked` |
| Formal | 4 Kani proofs: accepted names are safe path segments, slug ⇒ artifact name, kind round-trip | `cargo kani` (CI) |
| Runtime | exit-code contract (`0–4`), `{ok:false,error:{…,fix}}` envelope, `loom doctor`, the strict self-gate, release smoke test | `cargo test`, CI `build` |
| Feedback | `scripts/verify.sh`, pre-commit on commit/push, CI matrix, `--locked`, isolated `LOOM_HOME`, fixed seeds, ~16s warm suite | `scripts/verify.sh`, CI |
| Judgment | this file, the skill, PR template, CODEOWNERS, conventional commits | review |

**Choose the cheapest check that can catch the bug:**

- Pure logic or a parser invariant → unit test in its `src/core` module and a property in `tests/properties.rs`.
- A path or a compact parser boundary where a bounded proof is practical → also a `#[cfg(kani)]` proof in the same module. An exit code is covered by an integration test.
- CLI behaviour, a flag, a JSON payload or an error → integration test in `tests/cli_integration.rs` via `Workspace`.
- Generated HTML or gate interaction → a strict-clean case in `tests/core_parity.rs`.
- TUI layout → insta snapshot; TUI state → the model-based key-sequence proptest.
- A regression → the failing test first, then the fix.
- Docs, a skill or a flag name → update them in the same PR; no test can infer intent.

**Deliberately not used, and why:**

- TLA+, Lean/Coq, Z3, Verus, Prusti: loom has no distributed protocol or mathematical kernel. Kani exhaustively covers the one invariant that matters (accepted names are safe paths); the rest is deterministic parsing, where tests are cheaper and stronger.
- Fuzzing (`cargo-fuzz`): the lexers are total by property test. Add a target only after a crash escapes, not pre-emptively.
- Coverage gates: the suite is ~16s warm and integration-heavy. Coverage percentage is not the goal; the contract tests are.
- Tracing, metrics, canaries, feature flags: a local CLI has no service runtime. The observable contract is exit codes, `--json` and `loom doctor`.
- Codemod frameworks (`ast-grep`, `syn` scripts): there is no repeated structural migration at this size. Use `cargo fix`, `cargo clippy --fix` or a rust-analyzer rename; never a find-and-replace on Rust syntax.
- Newtypes for slugs and artifact names: the validators plus Kani are the boundary today. A `Slug`/`ArtifactName` newtype is a known refactor, not a prerequisite for a change.

When you add pure logic, add a property for its invariant. When a function guards a path or a compact invariant where an exhaustive bounded proof is practical, add a Kani proof as well. Static regexes go through `static_regex!(r"...")`; that is the one allowed `expect`.

## Layout
- `src/core/` is **pure**: no fs, clap, tui or env. Lexer, normalize, conformance (the gate), tokens, token index, components, style guide, gallery, diff.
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
- `src/core` purity has two guards: the fast, line-based regex in `scripts/hygiene.sh` and the structural AST test in `tests/core_purity.rs`, which flattens multiline `use` groups, rejects risky globs, aliases, `extern crate` renames, `#[path]`/`#[cfg_attr]` modules and `include!`, and ignores comments and strings. Macro token streams are otherwise opaque to it. Add a new impure module to both.
- Tests: integration tests use the `Workspace` helper in `tests/cli_integration.rs` (isolated `LOOM_HOME` + cwd). Never read or write the real `~/.loom` from tests. Property tests use the shared `config()` in `tests/properties.rs` and never a random seed.
- Before you call a change done, run `scripts/verify.sh` and report the command and its result. "Tests pass" without the command and output is not evidence.
- A behaviour change needs an integration test. Pure logic gets unit tests in its `src/core` module.
- Delete dead code and unused dependencies; never add `#[allow(dead_code)]` or keep a crate "for later". `cargo tree -d` shows duplicates; remove a dependency in the PR that removes its last use.
- Never weaken a lint, test, proof or the hygiene script to make a change pass. Fix the cause. If a check is wrong, change it deliberately and say why in the PR.
- Snapshots: only the TUI uses `insta`. Review the diff, run `cargo insta test --accept`, and commit the `.snap`; never blanket-accept.
- Kani proofs are for invariants, not coverage: add one where exhaustive truth matters (path safety, parser bounds, round trips), with a tight `#[kani::unwind]`. Kani runs in CI; a local install is optional.
- Errors carry a `fix`. Ignore an error only for best-effort cleanup or close; never `let _ =` a primary read, write or rename.
- A new or changed flag or command needs matching updates to `docs/commands.md` and `skills/loom/SKILL.md`. User-visible changes get a line in `CHANGELOG.md` under `Unreleased`.
- `docs/` is the source of the GitHub wiki. `.github/workflows/wiki.yml` renders it with `scripts/docs-to-wiki.sh` and republishes it on every push to `main`. Never edit the wiki by hand. A new docs page needs an entry in that script's page list, or the render fails.
- Don't add runtime dependencies on network or external tools in tests. `agent-browser` is optional and reported by `loom doctor`.
- Git: branch per change (`feat/…`, `fix/…`, `chore/…`), conventional commits (enforced by `scripts/commit-msg.sh`), PR into `main`. The `main` ruleset requires every CI check and a code-owner review (`.github/CODEOWNERS`); only the owner can bypass it, and only through a PR. A PR may stack on another open PR; say so in its body. Never push to `main` directly or force-push shared branches.
- Don't commit anything from `~/.loom`, or the local-only paths in `.gitignore` (`plans/`, `PLAN.md`, `reports/`, `research_notes/`, `.lavish/`).

## Backlog
`plans/` (local, gitignored) has self-contained task specs. Start at `plans/README.md`.
