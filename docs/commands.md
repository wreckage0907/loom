# Commands

| Command | What it does |
|---|---|
| `loom` | TTY: the two-pane artifact menu (`/` fuzzy search, `e` expand, `Enter` opens in the browser) · non-TTY: compact snapshot with per-kind counts (`categories` in `--json`) |
| `loom list` | Systems with token counts, source, age, and the bound marker. `--kind <all\|system\|artboard\|doc\|diagram\|other>` or `--project <dir>` lists the artifact menu instead |
| `loom show [slug]` | Deep view: metadata, provenance, settings, rules, artifact check status |
| `loom context [slug]` | **Read this first:** a short index with the rules, token names by role, page layouts, components, and the commands that fetch the rest. `--tokens <group,…>` prints the values of those groups, `--full` everything at once. See the [agent contract](agent-contract.md#read-the-system-then-build) |
| `loom component [name]` | List the system's recipes, page layouts first, print one (`--css`, `--html`), or `--css` alone for the whole bundle |
| `loom open [slug\|kind/name\|file]` | Render-if-stale and open the style guide, or open an artifact by id or path in the default browser (`--no-open`, `--regenerate`) |
| `loom gallery [slugs…]` | One side-by-side candidate comparison page in the browser |
| `loom use <slug>` | Bind the current directory (or `--dir`) to a system |
| `loom check <file\|kind/name>` | Strict purity gate: token pools + YAML deterministic rules (`--lenient` / `--strict`). A stored artifact is checked against the system in its sidecar |
| `loom rules [slug]` | Render merged Do/Don't rules (read-only) |
| `loom extract <url\|path>` | Harvest tokens from a live site, codebase, or saved harvest (`--dark`, `--code`, `--from-harvest <file\|->`, `--print-harvester`, `--viewport WxH`, `--wait ms`) |
| `loom init [slug]` | Starter system with light and dark tokens, five [page recipes](components.md#page-recipes), a button, a text field and a style guide. A system folder that is already there is left alone |
| `loom import <path\|->` | Make a system from a [DESIGN.md](#designmd), a tokens.css file or folder, or a legacy `~/.design-studio` system (`--slug`, `--name`). The source is never modified |
| `loom export [slug] --format design-md` | Print the system as a [DESIGN.md](#designmd) on stdout |
| `loom rename <old> <new>` | Rename a slug, or a token when `old` starts with `--` (`--token`, `--system`). A token is renamed in `tokens.css`, `tokens.json` and the recipes, or in none of them if a file cannot be written |
| `loom diff [slug]` | Non-destructive re-extract delta. `--fresh` takes a tokens.css file or folder, harvest JSON, a [DESIGN.md](#designmd) or a URL (`--from-harvest`, `--apply`, `--write-audit`) |
| `loom new <kind> <name>` | Create an `artboard`, `doc`, `diagram` or `other` artifact with a sidecar (`--title`, `--system`, `--label`, `--from`, `--project`, `--no-project`, `--force`, `--open`). See [Artifacts](#artifacts) |
| `loom doctor` | Health check: config schemas, systems, bindings, external tools |
| `loom completions <shell>` | Print a shell completion script |

Global flag: `--json`. Per-command help: `loom <command> --help`.

## Open a style guide

`loom open <slug>` reuses the cached `style-guide.html` when it is current. To refresh the layout after upgrading, run `loom open <slug> --regenerate --no-open` and reload the file. Omit `--no-open` to launch it immediately.

The guide opens on Overview. Search for section names, components or tokens in the sidebar or the **Sections** menu on small screens. Local links survive a reload: `#palette` (Colors), `#typography`, `#spacing`, `#radius`, `#shadows`, `#breakpoints`, `#motion`, `#components` and `#rules` open a section, `#color--color-text` a color, `#token--space-4` any other token and `#component-button` a recipe. In a system without spacing tokens `#spacing` opens Corner radius. The older `#elevation` opens Shadows, or Motion in a system without shadows. A link to something the system does not have opens Overview.

## New project: extract → gallery → use

Agents create candidates non-interactively, you pick with your eyes, then bind the winner:

```bash
loom extract stripe.com --slug cand-a
loom extract linear.app --slug cand-b
loom extract vercel.com --slug cand-c

loom gallery cand-a cand-b cand-c      # side-by-side page in the browser
loom use cand-b                        # bind this project to the winner
loom open cand-b                       # inspect the rendered style guide
```

`loom gallery` shows each candidate's mini palette strip, type specimen, and component preview on one page. `loom use` writes the binding to the global config; it never adds a file to the repo.

`--dark` harvests the dark colour scheme and merges it into the system as a dark block, so run it after the light extract: `loom extract stripe.com --slug cand-a --dark`.

## DESIGN.md

[DESIGN.md](https://github.com/google-labs-code/design.md) is one markdown file with a design system's tokens as YAML and its guidance as prose. loom reads and writes version `alpha` of the format.

```bash
loom import path/to/DESIGN.md                    # the slug comes from the file's name, or --slug
curl -fsSL <raw-url> | loom import -             # one on the web; loom has no HTTP client of its own
loom diff <slug> --fresh path/to/DESIGN.md       # what moved in a newer version, before --apply
loom export <slug> --format design-md > DESIGN.md
```

### What becomes what

| DESIGN.md | loom |
|---|---|
| `colors.primary` | `--color-primary` |
| `colors.light.ink`, `colors.dark.ink` | `--color-ink` in the light and in the dark theme |
| `typography.body.fontSize` | `--text-body-size`, and in the same way `-family`, `-weight`, `-line-height`, `-letter-spacing`, `-feature` and `-variation` |
| `rounded.md`, `spacing.md` | `--radius-md`, `--spacing-md` |
| `motion.fast.duration` | `--motion-fast-duration`, and in the same way `-delay` and `-easing` |
| `{colors.primary}` as a value | `var(--color-primary)`, where CSS gives it the same value in every theme, and the value itself elsewhere |
| `name`, `description` (or the first paragraph of Overview) | `name`, `description` in `loom.yaml` |
| The list items under Do's and Don'ts | Do and Don't rules, as guidance. loom never turns prose into a rule that `loom check` enforces; add `enforce` yourself |

Groups inside a section join with a dash: `colors.surface.card` is `--color-surface-card`. loom adds `--spacing-0` and `--color-transparent` when the file has no zero or transparent, because the strict gate takes both only from a token.

### What does not come through

Nothing is dropped in silence. An import and a diff list on stderr, or under `notes` in `--json`, each value that loom could not use, with its path and the reason: a unit that the format does not allow, a reference to nothing, or a key that is not in the format. `components` in the JSON names the components in the file. A loom recipe is HTML and CSS, so somebody has to [build those](components.md) from their entries. The rest of the prose stays in `DESIGN.imported.md`, a copy of the file in the system's folder.

An export lists the same way what the YAML has no place for. Shadows, breakpoints, computed values such as `clamp(…)`, and any token besides a color that changes with the theme are in the prose. So are the recipes, by title and summary. A rule with `enforce` keeps its text and loses its check. Only the system's own rules are in the file, not the global ones.

A system that came from a DESIGN.md has the same tokens, themes and rules after an export and an import. In one from elsewhere the names can change, because an import names every token after its section: `--ink-gray-9` is exported as `colors.ink-gray-9` and comes back as `--color-ink-gray-9`.

In a system with a dark theme, a color that only the light theme has goes in `colors.light`. The other sections have no themes, so there such a token counts for both, and the export says so. A system with no dark theme has one set of values, whatever selector they are under.

A file with no usable tokens in YAML is refused, and so is one that breaks the format: YAML that does not parse, or a section or a key that is there twice.

### Update from a newer file

`loom diff <slug> --fresh DESIGN.md` compares three versions: the file from the last import, the system as it is now, and the new file. A token or a rule that you changed in loom stays yours. The diff also covers the dark theme (`dark` in `--json`) and the rules (`rules.added` and `rules.removed`). `--apply` updates `tokens.css`, `tokens.json`, `DESIGN.imported.md`, and `loom.yaml` when rules changed. Comments in the files that it rewrites are not kept.

- **Rules:** a diff takes away only a rule that is as loom imported it. One with other words, another id or an `enforce` is yours.
- **References:** a token that one side drops stays when a token of the other side points to it, and the diff says so. If tokens of the two sides would point to each other in a circle, `--apply` stops and names them.
- **Other conditions:** `--apply` writes a light and a dark theme. It stops and changes nothing when `tokens.css` says more than that: values under `.sepia`, `@media print`, `@supports`, `@layer` or `:not(…)`, or a token that only the light theme has. This holds for every source, not just a DESIGN.md.
- **Systems from elsewhere:** the first diff only adds. Its `--apply` keeps the file, and from then on the system follows it: a token that has the same value in both goes away when a later file drops it. The diff lists each one before you apply it.

## Extract with any browser tool

`loom extract <url>` drives [agent-browser](https://github.com/vercel-labs/agent-browser). Without it, or with another tool you already use, run loom's harvester yourself and pipe the result back:

```bash
loom extract --print-harvester > harvester.js    # the in-page script (--json wraps it as {"script": ...})
# run harvester.js in the page: Playwright's page.evaluate, a DevTools console,
# an agent's browser tool. It returns one JSON string.
pbpaste | loom extract --from-harvest - --slug cand-a
```

`--from-harvest -` reads stdin and accepts the JSON as is or still string-encoded, as consoles print it. For the dark theme, switch the page to a dark colour scheme before running the script and add `--dark`.

The screenshot `loom extract <url>` saves to `systems/<slug>/screenshot.png` is provenance only. If it can't be taken, the harvest still succeeds, a note goes to stderr, and the `--json` payload leaves `screenshot` out.

## Artifacts

A loom artifact is one HTML page. Design systems are the `system` kind and live in `systems/<slug>/`. Every other kind is stored in `~/.loom/artifacts/<kind>/<name>.html`, with a `<name>.yaml` sidecar beside it ([schema](storage.md#artifact-sidecar)).

| Kind | `loom new` writes | `--from` | System |
|---|---|---|---|
| `artboard` | Frames scaffolded from the system's tokens and recipes | An HTML page to store as-is | Required (`--system`, `LOOM_SYSTEM`, or the binding) |
| `doc` | Markdown rendered to a page (tables, task lists, footnotes) | Markdown, or `-` for stdin | Not allowed |
| `diagram` | A blank page, with the system's tokens inlined when `--system` is given | An HTML page | Optional |
| `other` | Same as `diagram`; needs `--label` (for example `moodboard`) | An HTML page | Optional |

The project defaults to the git root of the current directory. `--project <dir>` overrides it and `--no-project` leaves it out. A title comes from `--title`, then the page's `<title>` (or a doc's first `# heading`), then the name.

```sh
loom new artboard checkout --system penny --json      # id: artboard/checkout
loom new doc release-notes --from NOTES.md --json     # id: doc/release-notes
loom new diagram order-states --system penny --json   # agent fills in the SVG
loom check artboard/checkout --json                   # gated against penny (from the sidecar)
loom list --kind all --json                           # {"artifacts": [...], "warnings": [...]}
loom open doc/release-notes
```

Each `list --kind` entry has `id`, `kind`, `name`, `title`, `path` and `legacy`, plus `label`, `system`, `project`, `created`, `updated` and `bound_dirs` when they apply. Entries come in kind order (system, artboard, doc, diagram, other), then by title. Artboards made before this layout stay in `systems/<slug>/artifacts/`. They are listed with `legacy: true`, and their `id` is their path. A sidecar that does not parse, or a page that is missing, becomes a `warnings` line, and the rest of the menu still lists.
