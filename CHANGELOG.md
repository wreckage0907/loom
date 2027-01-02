# Changelog

All notable changes to loom. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow [SemVer](https://semver.org/) (pre-1.0: minor bumps may change the JSON contract).

## [Unreleased]

### Added
- `loom import DESIGN.md` makes a system from a [DESIGN.md](https://github.com/google-labs-code/design.md) (version alpha): the YAML becomes `tokens.css`, `light` and `dark` color groups become themes, and the Do's and Don'ts become guidance rules. It lists what did not map, on stderr and as `notes` and `components` in `--json`. `loom import -` reads one from stdin, as in `curl -fsSL <raw-url> | loom import -` (#7).
- `loom export [slug] --format design-md` prints a system as a DESIGN.md on stdout. Tokens that the format cannot hold, such as shadows, are in its prose and listed on stderr (#7).
- `loom diff <slug> --fresh DESIGN.md` shows what a newer DESIGN.md changes in both themes and in the rules, and keeps your own edits. A token that one side drops stays when the other side points to it. In `--json` this adds `dark`, `rules` and `notes`; the output for other sources has not changed (#7).
- Page recipes: a recipe with `level: page` in `components.yaml` is a page layout, such as a shell, a header or a form. `loom context` lists page layouts under `pages`, apart from `components`, so an agent starts a screen from one instead of inventing margins and widths. `loom component` lists them first, and its entries and those of `loom context --full` have a `level` (#66).
- `loom init` writes five page recipes (page shell, page header, list, form, empty state), a button and a text field. The starter also gains a dark theme, a breakpoint, border and column widths, and a color for text on the primary color. Existing systems do not change (#66).
- A new artboard has a style for desktop frames: `class="desktop"` in place of `class="phone"` makes a 1280×800 frame (#66).
- `loom context --tokens <group>[,<group>]` returns the values of the token groups a task needs. Each group has its light values, only the dark values that differ, the comments beside the tokens, and separately any value that applies only under a media query or a class (#39).
- The guide has a section for each scale: Typography, Spacing, Corner radius, Shadows, Breakpoints and Motion. Each token has its name and raw value beside a sample (Motion is text only), and sidebar search finds it. Type sizes use the family, weight and line height the system pairs with them, and a token that changes with the theme shows each value beside its own sample. Values Loom cannot draw say why. Sections without tokens are left out, and `#spacing` and `#elevation` links still open the right place (#56).
- The guide's Components section lists each recipe by name beside its examples, with guidance, code and a copyable `loom component` command under **Guidance and code**. A Preview theme control switches the examples without changing the guide's own theme, and sidebar search finds components. Systems with one theme or no recipes are labeled as such (#55).
- The offline guide compares light and dark colors by token name. Search for a color to jump to its row and copy its name or CSS value. Unresolved aliases and colors Loom cannot draw are flagged instead of shown as an empty swatch (#54).
- Offline style guides open on Overview with searchable sections, a phone picker and bookmarkable recipe links. Run `loom open <slug> --regenerate` to refresh a cached guide (#53).
- `install.sh` installs the latest release in one command: `curl -fsSL https://raw.githubusercontent.com/wreckage0907/loom/main/install.sh | sh`. It verifies the checksum, puts `loom` in `~/.local/bin`, and copies the agent skill to `~/.agents/skills` (and `~/.claude/skills` when Claude Code is installed).
- `scripts/verify.sh` runs format-check, clippy, hygiene and the test suite in one deterministic pass.
- `tests/core_purity.rs` parses every `src/core` file and rejects impure imports and paths structurally, so multiline `use` groups, aliases and comments cannot fool the hygiene regex.
- `loom check` gates the lengths in `@media` and `@container` conditions: a breakpoint that is not a token value is an `off-system-length` violation with `prop: "@media"` (strict mode only). A breakpoint passes when it matches any length token; a zero length is exempt. The fix hint lists the system's breakpoint scale (up to the 6 closest, ascending) and offers using one of them, adding a token, or declaring a gap, since `var()` cannot be used in a media or container condition, and asks for a token when the system has none (#9).
- `loom check` gates colors and lengths written by inline `<script>` style assignments, `setProperty`, `cssText` and `setAttribute('style', …)` by turning each whole-value string literal into a declaration checked like CSS; unrelated strings, comments and regex literals that only mention `.style` are not flagged, while concatenations, runtime-built values and template literals remain untraced (#14).

### Changed
- Frames in a new artboard have no padding of their own, so the system decides a screen's margins. Stored artboards do not change (#66).
- **Breaking:** `loom context` returns a short index instead of every token twice: the description, the rules, all token names grouped by role, one line per recipe, and the commands that fetch the rest. A system with 1,000 tokens and 13 recipes goes from 335 KB to 14 KB. Pass `--full` for the earlier output, which has not changed. In the new default `tokens` holds names instead of values, a rule is `{id, text, enforced}`, a recipe is `{name, root, rule}`, and `tokensCss`, `artifacts`, `boundDirs`, `provenance`, `viewer`, `check` and the paths other than `systemDir` are only in `--full` (#39).
- `docs/development.md` is now the full verification reference: the layers, the test map, determinism rules, CI jobs, optional deep checks, the core purity contract and troubleshooting.
- `AGENTS.md` names the cheapest check for each kind of change, defines what is deliberately not used, and requires the verifier's output as evidence.
- The loom skill gained a gate-first verification loop; its evaluation rubric no longer names a nonexistent `evaluate` command and writes reports as doc artifacts under the current store paths.
- `scripts/hygiene.sh` also rejects `std::io`, `std::os`, `crate::browser` and `crate::catalog` inside `src/core`.
- `loom check` lists core violations (colors, lengths, undefined `var()`, media conditions) in source order instead of the order the checker found them; YAML rule violations still come last (#13).

### Fixed
- `loom context --full --json` reads edited token values from CSS without overwriting harvest observations or a hand-edited file (#72).
- `loom diff --apply` no longer loses values that hold only under a class, another theme or a condition, such as `.sepia { --color-ink: brown }` or a rule in `@supports`. It wrote the last such value over the light one and dropped the rule. It now refuses and changes nothing, and a diff compares only page-wide values. It also draws the style guide before it writes, so a mistake in a recipe, a rule or an artifact no longer leaves a half-updated system (#7).
- `loom rename` on a token also renames it in the system's recipes and their `canvas`. The recipes kept the old name and failed `loom check` (#66).
- `loom rename` on a token rejects a new name that is not a token name, such as `--bad name`, and changes nothing when one of the files cannot be written (#66).
- `loom init` refuses a system folder that exists without a `loom.yaml` instead of overwriting the files in it. When it fails, it removes the folder it created, so it can be run again (#66).
- The guide no longer shows made-up type sizes and weights when a system names its sizes in a way Loom did not know, such as `--text-sm-size` or `--text-sm`. It shows every size the system defines, where it used to stop at 12.
- A token rule that excludes the dark theme, such as `:root:not([data-theme="dark"])`, counts as light. Style guides showed its colors as dark, and `loom extract --dark` removed the rule.
- Style guides keep recipe `:root` variables available inside specimens and open the correct section or recipe when a specimen reuses its ID.
- `loom check` fix hints for an off-scale breakpoint name the system's breakpoint scale (up to the 6 closest, ascending) instead of a single near value, which could read as "shrink the query". The hint also offers adding a breakpoint token or declaring a gap (#12).
- `loom check` fix hints for off-system lengths name the nearest tokens the system defines, such as `var(--space-3) (12px)`, instead of a `--spacing-*` prefix the system may not have (#6).
- A `{` inside a quoted string between top-level rules, such as `[data-x="a{b"]`, no longer makes the lexer skip the rest of the stylesheet, so later declarations and breakpoints are checked. An escaped quote (`\'`) or an unterminated one is treated the same way.
- An unclosed `<script>` inside an HTML comment no longer hides every later script from `loom check`, and a write followed by a next-line `//` comment is still gated.
- The generated style guide and artboard now gap-declare breakpoint lengths that appear only inside the inlined `tokens.css` (and artboard components), so they still pass strict `loom check` for systems whose token file carries `@media` queries.

### Removed
- The unused `anyhow` dependency.
- The unused `predicates` dev-dependency.

## [0.1.1] - 2026-12-07

### Added
- Prebuilt binaries for Linux (x86_64) and Windows (x86_64) on the release page, next to macOS (Apple silicon).
- `loom extract --print-harvester` prints the in-page token harvester, and `--from-harvest -` reads its JSON from stdin, so any browser tool (Playwright, a DevTools console, an agent's browser) can harvest a site without agent-browser. String-encoded JSON, as consoles print it, is accepted as is.
- CI builds the release binary on Linux, macOS and Windows and runs it, and keeps each build as a downloadable artifact.

### Changed
- The reference docs are published to the GitHub wiki, generated from `docs/` on every push to `main`.
- The README is rewritten as a short tour: a recorded demo of the menu, the five steps from a system to a gated page, and the example artboard.
- When agent-browser is missing, `loom extract <url>` and `loom doctor` say so, give the install command, and point to the any-browser route. A failed browser command no longer claims the tool is missing.

### Fixed
- `loom extract <url>` failed for every new system: the screenshot was saved into a system folder that did not exist yet. It now lands in the cache and moves in once the system exists.
- A screenshot that can't be taken no longer fails the harvest. The tokens are saved, a note goes to stderr, and the `--json` payload leaves `screenshot` out.

## [0.1.0] - 2026-12-07

The first public release.

### Added
- **A global store.** Design systems, artifacts and project bindings live under `~/.loom` (or `$LOOM_HOME`). `loom use` binds a directory by path, so nothing is written into your repos.
- **Design systems.** `loom init` writes a starter system. `loom extract` harvests a live site (light and dark, through the optional `agent-browser`), a codebase, a token file or a saved harvest into one canonical `tokens.css`. `loom import` copies an existing token directory or file. `loom diff` shows what moved before a re-extract overwrites anything.
- **Style guides and galleries.** `loom open` renders a system's palette, type, spacing, radii and components with a light/dark toggle and a PASS/FAIL badge. `loom gallery` puts candidate systems side by side.
- **Component recipes.** A system can ship `components/` (`components.yaml` plus `<name>.css` and `<name>.html`) built only from its tokens. `loom component` prints them and every new artboard inlines them.
- **Artifacts.** `loom new <kind> <name>` scaffolds artboards, docs (rendered from markdown), diagrams and other pages, each filed under its project with an optional system in a YAML sidecar. `loom list` prints them by kind or project.
- **A strict gate.** `loom check` traces every colour and length to a token, an alpha blend of one, or a declared gap echoed in a visible legend, and runs YAML Do/Don't rules in the same pass. `oklch()` and `oklab()` are understood.
- **A terminal menu.** Bare `loom` opens a two-pane artifact menu with categories and counts on the left and artifacts grouped by kind or project on the right. `/` fuzzy-searches, `e` expands a row and `Enter` opens the page in the browser.
- **An agent contract.** Every command takes `--json`, failures share one `{ok:false,error:{kind,exitCode,message,fix}}` envelope, and exit codes 0–4 mean the same thing everywhere. `loom context --json` hands an agent the tokens, rules and recipes in one call, and `loom doctor` checks the setup.
- **One agent skill.** `skills/loom` covers design systems, artboards, docs, diagrams and other pages, with extraction recipes, critique rubrics and a complete example artboard.

[Unreleased]: https://github.com/wreckage0907/loom/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/wreckage0907/loom/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/wreckage0907/loom/releases/tag/v0.1.0
