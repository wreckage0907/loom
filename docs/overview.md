# How loom works

A small Rust CLI with three faces:

- **Terminal**: a two-pane menu of your artifacts. Categories are on the left: design systems, artboards, docs, diagrams, other. The artifacts are on the right. `/` fuzzy-searches them, and `Enter` opens one in the browser. It lists and launches, nothing else.
- **Browser** — every artifact is one HTML page. A design system opens on Overview in a searchable, offline style guide.
- **Agents** — strict, deterministic subcommands (`context`, `check`, `rules`, `--json`, exit codes `0–4`) so coding agents can scaffold, gate, and compare systems without reading prose.

Every design system lives in a global `~/.loom/` store. Nothing is written inside your repos.

## Browse a design system

Choose a system in the terminal or run `loom open <slug>`. Overview shows where the snapshot came from, the themes it supports, the check result at generation time and a sample of the rules.

Search the sidebar for a section, component or token, then press Tab and Enter to open a result. On a phone, open **Sections** first. Escape clears the filter without changing the page. Choose **Components** for individual recipes or **Rules** for all conventions and the viewer's exception legend.

**Colors** groups tokens by family. Each row keeps the light and dark swatches side by side when you switch the guide theme. A checkerboard shows transparency. Select the name or either CSS value to copy it. From a search result, press Tab to reach the name and Enter or Space to copy.

**Override** means the dark theme defines the token, even if the value matches. **Inherited** means the light declaration still applies. For example, `var(--ink)` can point to a different color when dark mode overrides `--ink`. **Dark only** and **No dark theme** mark missing samples. An alias such as `var(--ink, #123)` shows its fallback only when `--ink` is undefined. If Loom cannot resolve an alias, or a browser would reject or theme the color itself (`oklch(60%, 0.2, 40)`, `CanvasText`), the row says so instead of drawing a swatch. You can still copy the CSS value.

![Colors in the phone layout](images/guide-phone.png)

Each scale has its own section, with the exact name and raw value of every token. All but Motion put a sample beside the value. When a token differs between the light and dark theme, each theme has its own value and sample. Select a name or value to copy it. A section appears only when the system has tokens for it.

- **Typography** shows each size at its real size. It uses the family, weight and line height that the system pairs with the size by name, as in `--font-size-title` and `--line-height-title` or `--text-sm` and `--text-sm--line-height`. A weight or line height in the token's comment works too: `/* weight 700, line-height 1.5 */`. Numbered scales such as `--type-1` and `--font-weight-1` are not treated as pairs.
- **Spacing** draws bars to one scale. They have their real size where there is room and shrink together on a phone.
- **Corner radius** and **Shadows** put each token on a real box.
- **Breakpoints** lists tokens with `screen`, `breakpoint` or `bp` in their name, the same names `loom check` uses, from narrow to wide. A name that also says another scale, such as `--screen-radius`, goes there. A length that only equals a breakpoint stays where its name puts it.
- **Motion** lists durations, easing curves and transitions as text.

If an alias points nowhere, or a value is not something Loom can draw, the row says so and keeps the raw value.

![Type sizes with the weight and line height each one uses](images/guide-typography.png)

![Breakpoints in the phone layout](images/guide-breakpoints-phone.png)

**Components** lists each recipe by name beside its examples. Page layouts are marked **Page** and use the full width. Open **Guidance and code** under an example for the rule, notes, variants, sizes, states, import, source, usage code and the `loom component` command. Select a code value to copy it.

**Preview theme** switches the examples between the system's light and dark themes. The button in the header changes only the guide, so you can check a dark component from a light page. When a system defines one theme, the guide says **Light only** or **Dark only** instead.

A system without recipes shows **Illustrative examples**, which Loom draws from the tokens. They are not components you can import. If that system has no dark theme, the dark choice is marked **Loom preview** because it uses Loom's viewer colors.

![A dark component preview in a light guide](images/components-dark.png)

Bookmark a section, token or recipe in the local file. Back, Forward and reload work offline. Printing or disabling JavaScript shows all sections together.

The file is a snapshot. To update an older guide after upgrading Loom, run `loom open <slug> --regenerate`. Add `--no-open` to rebuild without launching the browser.

## Terminal menu

```text
$ loom
  ~/work/shop                                                    9 artifacts │ [menu]

  ┌─ loom ──────────────────────────────────────────────────────────────────────────┐
  │                                                                                 │
  │  / to search                                                       9 artifacts  │
  │─────────────────────────────────────────────────────────────────────────────────│
  │    Everything        9 │   Design systems ──────────────────────────────────── │
  │    Design systems    2 │   › Penny                                    2d ago  │
  │    Artboards         4 │   › Stripe reference                         5d ago  │
  │    Docs              2 │                                                       │
  │    Diagrams          1 │   Artboards ───────────────────────────────────────── │
  │    Other             0 │   › Checkout, three states     penny · shop  1h ago  │
  │                        │   › Onboarding                 penny · shop  1d ago  │
  │      ↑/↓ nav  |  ←/→ pane  |  / search  |  e expand  |  enter open  |  q quit  │
  └─────────────────────────────────────────────────────────────────────────────────┘
```

The look follows the Grok Build TUI: a near-black ground, one light ink, greys for everything secondary, and a filled bar on the selected row. `NO_COLOR` turns the colors off. The menu is only a launcher. Agents create artifacts with `loom new`, and the visual truth is the page in the browser.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/wreckage0907/loom/main/install.sh | sh
```

The script installs the latest release on macOS (Apple silicon) or Linux (x86_64), verifies its checksum, puts `loom` in `~/.local/bin`, and copies the agent skill to `~/.agents/skills/loom` (and `~/.claude/skills/loom` when `~/.claude` exists). `LOOM_VERSION`, `LOOM_INSTALL_DIR` and `LOOM_SKILLS_DIR` override the release, the binary folder and the skills folder.

Elsewhere, build from source:

```bash
cargo install --locked --git https://github.com/wreckage0907/loom   # builds the single `loom` binary
cargo install --locked --path .                                    # or from a clone
```

On Windows, download the `.zip` from Releases and put `loom.exe` on your `PATH`.

Optional externals:

- **`agent-browser`** — used by `loom extract <url>` (live rendered-site harvest). Install it with `npm install -g agent-browser && agent-browser install`. Without it, harvest with any browser tool: `loom extract --print-harvester` prints the script and `loom extract --from-harvest -` reads its JSON ([details](commands.md#extract-with-any-browser-tool)).
