<p align="center">
  <img src="docs/images/banner.png" alt="loom: own your design systems, gate every artifact against them">
</p>

<p align="center">
  <a href="https://github.com/wreckage0907/loom/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/wreckage0907/loom?style=flat-square&color=d97706"></a>
  <a href="https://github.com/wreckage0907/loom/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/wreckage0907/loom/ci.yml?branch=main&style=flat-square&label=ci"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-2c2a26?style=flat-square"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#a-five-minute-tour">Tour</a> ·
  <a href="https://github.com/wreckage0907/loom/wiki">Docs</a> ·
  <a href="https://github.com/wreckage0907/loom/wiki/Commands">Commands</a> ·
  <a href="https://github.com/wreckage0907/loom/wiki/Agent-contract">Agent contract</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

loom keeps your design systems in one place on your machine, and fails any HTML page that uses a colour or a size the system doesn't have.

**Your agents make the pages.** Artboards of an app's screens, docs, diagrams, moodboards. An agent writes them through the CLI and the bundled skill, from the system's tokens and its real component recipes.

**loom checks every one.** `loom check` traces each colour and length to a token, an alpha blend of one, or a gap you declared out loud. There's no model in the loop and no screenshot diffing: the same page gets the same verdict on any machine.

**You just browse.** Run `loom` in a project to see everything made for it. <kbd>Enter</kbd> opens a page in your browser.

<p align="center">
  <img src="docs/images/menu.gif" alt="The loom menu: categories with counts on the left, artifacts grouped by kind on the right, then a fuzzy search" width="100%">
</p>

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/wreckage0907/loom/main/install.sh | sh
```

That installs the latest [release](https://github.com/wreckage0907/loom/releases) on macOS (Apple silicon) or Linux (x86_64): `loom` goes in `~/.local/bin`, and the agent skill goes in `~/.agents/skills/loom`, plus `~/.claude/skills/loom` when Claude Code is installed. The download is checked against its published checksum. Then run `loom doctor` to check the setup.

<details>
<summary>Other ways to install</summary>

- **Windows:** download the `.zip` from [Releases](https://github.com/wreckage0907/loom/releases), put `loom.exe` on your `PATH`, and copy `skills/loom` into your agent's skills folder.
- **With Rust:** `cargo install --locked --git https://github.com/wreckage0907/loom`, then copy the skill from a clone: `git clone --depth 1 https://github.com/wreckage0907/loom && cp -r loom/skills/loom ~/.agents/skills/`.
- **Options:** `LOOM_VERSION=v0.1.1` pins a release, `LOOM_INSTALL_DIR` moves the binary, and `LOOM_SKILLS_DIR` picks one skills folder instead of the defaults.

</details>

`loom extract <url>` drives a real browser through the optional [agent-browser](https://github.com/vercel-labs/agent-browser). Without it, harvest with any browser tool you already have ([how](https://github.com/wreckage0907/loom/wiki/Commands#extract-with-any-browser-tool)). Everything else works offline.

## A five-minute tour

### 1. Get a design system

Start from a blank one, or pull one out of something that already exists:

```sh
loom init acme                                  # a clean starter system
loom extract ./my-app --slug app                # a codebase or a token file
loom extract https://stripe.com --slug ref      # a live site; add --dark to merge its dark theme
```

`loom open acme` opens an offline style guide on Overview. Search the sidebar or use **Sections** on a phone to jump to a section, component or token. Use `loom open acme --regenerate` to refresh an older guide.

<p align="center">
  <img src="docs/images/style-guide.png" alt="Style guide Overview with search, source, themes, check result and conventions" width="88%">
</p>

A system can also ship **component recipes**: HTML and CSS copied from your component library, built only from its tokens. Every new artboard starts with them, so a button is reused instead of redrawn. **Page recipes** do the same for whole layouts: a shell, a header, a list, a form, an empty state. `loom init` ships a set to start from.

<p align="center">
  <img src="docs/images/components-light.png" alt="Component recipes previewed in the light theme" width="49%">
  <img src="docs/images/components-dark.png" alt="The same recipes previewed in the dark theme while the guide stays light" width="49%">
</p>

### 2. Bind a project and hand it to your agent

```sh
cd ~/work/tasks-app
loom use acme          # remembered in ~/.loom; nothing is written to the repo
loom context --json    # a short index: rules, token names, recipes, and how to fetch the rest
```

With the skill installed, you just ask: *"make an artboard of the tasks screens on loom"*.

### 3. The agent builds pages from the system

```sh
loom new artboard tasks --title "Tasks, three screens"
```

The scaffold already holds the tokens, the recipes and a legend. The agent fills in the frames:

<p align="center">
  <img src="docs/images/artboard.png" alt="Three phone screens of a to-do app: Today, a form to edit a task in the dark theme, and an empty Upcoming list" width="100%">
</p>

<p align="center"><sub>The <a href="skills/loom/examples/tasks-artboard.html">example artboard</a> that ships with the skill, built on <code>loom init</code>'s starter system.</sub></p>

Docs, diagrams and anything else work the same way: `loom new doc notes --from notes.md`, `loom new diagram order-states`, `loom new other mood --label moodboard`.

### 4. Gate it

```sh
loom check artboard/tasks
```

A colour that isn't in the system fails, and the failure says how to fix it:

```text
loom check · card.html · system acme
● FAIL  mode: strict
declarations: 3 · colors: 1 · lengths: 0 · rules: 1
violations (1):
  line 3 · color = #2b6cb0 — OFF-SYSTEM color  #2b6cb0 (line 3, color — #2b6cb0)
    fix: Use a color from tokens.css, express it as an alpha blend of an existing color, or declare a gap with a matching legend entry.
```

Exit `0` means every value traces to the system. YAML Do/Don't rules run in the same pass. Add `--json` and an agent gets the same verdict as data.

### 5. Compare candidates

More than one system in the running? Put them side by side, then bind the winner:

```sh
loom gallery acme app
loom use app
```

<p align="center">
  <img src="docs/images/gallery.png" alt="The gallery comparing the Acme starter with a system extracted from a codebase: palette strips, type, radii, spacing and a component preview" width="88%">
</p>

## Highlights

- **One store, zero repo pollution.** Systems, artifacts and project bindings live under `~/.loom`. loom never writes inside your projects.
- **Deterministic.** No network or model calls in the gate. The parsers are covered by property tests, and Kani proofs check that every accepted name is a safe path.
- **A contract agents can rely on.** Every command takes `--json`. Failures share one `{ok:false,error:{kind,exitCode,message,fix}}` envelope, and exit codes 0–4 mean the same thing everywhere.
- **Any browser.** `loom extract --print-harvester` prints the in-page harvester, so Playwright, a DevTools console or an agent's own browser can do the harvest and pipe it back with `--from-harvest -`.
- **Diffs before overwrites.** Re-extract a system later and `loom diff` shows what moved before anything changes.
- **Reads and writes DESIGN.md.** `loom import DESIGN.md` makes a system from [the format](https://github.com/google-labs-code/design.md) that other design tools share, and `loom export <slug> --format design-md` prints one.
- **Plain HTML.** Every artifact is one self-contained file. It opens anywhere, with no build step and no server.

## Documentation

The reference lives in the [wiki](https://github.com/wreckage0907/loom/wiki):

| Guide | Covers |
|---|---|
| [How loom works](https://github.com/wreckage0907/loom/wiki/How-loom-works) | The terminal, browser and agent sides, and install details |
| [Commands](https://github.com/wreckage0907/loom/wiki/Commands) | Every subcommand and flag |
| [Storage](https://github.com/wreckage0907/loom/wiki/Storage) | The `~/.loom` layout and how a project finds its system |
| [Components](https://github.com/wreckage0907/loom/wiki/Components) | The recipe manifest, recipe CSS and specimen rules |
| [Rules and the gate](https://github.com/wreckage0907/loom/wiki/Rules-and-the-gate) | YAML Do/Don't rules, `enforce` kinds and what `loom check` checks |
| [Agent contract](https://github.com/wreckage0907/loom/wiki/Agent-contract) | Exit codes and the JSON error envelope |
| [Skills](https://github.com/wreckage0907/loom/wiki/Skills) | The agent skill that ships with loom |
| [Development](https://github.com/wreckage0907/loom/wiki/Development) | Building, the verification layers, the test map and the CI jobs |

The wiki is generated from [`docs/`](docs/), so a docs change goes through a pull request like any other.

## Contributing

Issues and pull requests are welcome. [Development](https://github.com/wreckage0907/loom/wiki/Development) covers building and testing, and [AGENTS.md](AGENTS.md) has the conventions: conventional commits, and `scripts/verify.sh` (format, clippy, hygiene and tests) green.

## License

[MIT](LICENSE)
