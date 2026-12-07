# Development

```bash
cargo test          # unit, core parity, CLI integration, property tests
cargo build         # single binary at target/debug/loom
pre-commit install  # lint on commit, conventional message on commit-msg, tests on push
cargo kani          # bounded proofs (optional locally; CI runs them)
```

Contributor and agent conventions, including the verification layers: [`AGENTS.md`](../AGENTS.md).

`src/core/` is pure (no fs, clap, or tui): CSS lexer, normalization/aggregation, conformance (34 pinned parity cases plus YAML rules), tokens, style guide, gallery, and diff. Commands are thin orchestrators; `harvest/` and `templates/` are embedded with `include_str!`.
