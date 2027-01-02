# Exit codes and the agent contract

| Code | Meaning |
|---|---|
| `0` | pass / success |
| `1` | check or rule violation |
| `2` | usage, YAML schema, or config error |
| `3` | missing system, file, or binding |
| `4` | external tool failure (`agent-browser`, browser open) |

Every error also prints a `fix:` hint. In agent loops, always pass `--json`: success payloads are stable per command, and failures are a stable envelope on stdout so `jq` can parse both:

```json
{
  "ok": false,
  "error": {
    "kind": "not_found",
    "exitCode": 3,
    "message": "no system selected for `/path/to/repo`",
    "fix": "Run `loom use <slug>` in this project, or pass `--system <slug>`."
  }
}
```

Check reports include `ok`, `mode`, `violations` (`rule`, `line`, `prop`, `value`, `message`, `fix`), `gaps_used`, `stats`, and `guidanceChecklist`.

## Read the system, then build

1. **Read the index.** `loom context --json` returns the description, the merged rules, every token name grouped by role, one line per page layout and per component, and the commands that fetch more. It is short enough to read in full: about 14 KB for a system with 1,000 tokens and 13 recipes.
2. **Fetch what the task needs.** `loom context --tokens color-surface,spacing --json` returns the values of those groups. `loom component <name> --json` returns a recipe with its CSS and HTML, for a page layout as well as a component.
3. **Build, then gate.** Start from a page recipe and fill it with components. When none fits, build the layout from tokens and declare the gap. Run `loom check <file> --json` and fix what it reports until it exits `0`.

```json
{
  "slug": "acme",
  "name": "Acme",
  "description": "…",
  "systemDir": "/Users/you/.loom/systems/acme",
  "rules": { "do": [{ "id": "…", "text": "…", "enforced": false }], "dont": [] },
  "tokens": {
    "count": 46,
    "darkOverrides": 12,
    "notation": "--a-{b,c} stands for --a-b and --a-c",
    "groups": [{ "group": "color-text", "count": 4, "names": ["--ink", "--ink-{soft,faint,inverse}"] }]
  },
  "pages": [{ "name": "page-shell", "root": "acme-shell", "rule": "Start every screen here." }],
  "components": [{ "name": "button", "root": "acme-button", "rule": "Use for every action." }],
  "commands": { "tokens": "loom context acme --tokens <group>[,<group>] --json", "component": "…", "rules": "…", "full": "…", "check": "…" }
}
```

- **Names are complete.** A pattern is used only when every combination in it exists, so `--ink-{red,gray}-{1,2}` always means four real tokens.
- **Groups** are color families (`color-surface`, `color-text`, `color-gray`…), then `typography`, `spacing`, `radius`, `shadows`, `breakpoints`, `motion` and `other`. Families of fewer than five colors that are not a common role share `color-other`. Empty groups are left out.
- **`pages`** holds the recipes with `level: page`. It is empty when the system has no page layouts. `loom component --json` and `--full` list all recipes together, each with its `level`.
- **`enforced: true`** means `loom check` tests the rule. The others are guidance for you to follow.

`--tokens` returns `{slug, tokensCssPath, groups}`. Each group has:

| Key | Holds |
|---|---|
| `light` | Name to value, in the order of the file |
| `dark` | Only the names that the dark theme declares with another value, or adds. An alias such as `var(--gray-1)` is not repeated when only its target changes |
| `scoped` | Values that apply only under a condition or a class, as `{scope, values}` with a scope such as `@media (min-width: 900px) :root`. Left out when there are none. A feature query such as `@supports (color: oklch(1 0 0))` counts as met, so its values are in `light` and `dark` |
| `notes` | The comments beside the tokens in `tokens.css`. Left out when there are none |

An unknown group exits `3` and an empty one exits `2`. The `fix` lists the groups the system has. Both views read `tokens.css`, so they are right after a hand edit, even when `tokens.json` is stale or missing.

`loom context --full --json` returns everything at once: current token values, `tokens.css`, settings, recipe details and artifacts. `tokens.lightMap` and `tokens.darkMap` come from the current page-wide CSS, even when the on-disk index is out of date. For values specific to a selector or condition, use the grouped view or read `tokensCss`. Harvest category arrays keep observations only for unchanged values in the same theme; a hand edit has no measured frequency. It passes 300 KB for a large system, so use it in a script, not to brief an agent. Up to version 0.1.1 this was the default.
