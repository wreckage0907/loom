# Design systems

A loom system is lookup data: named tokens with exact values, rules written with numbers, and recipes of the real components. A model follows what it can look up and invents the rest. Your job is to leave it nothing to invent.

Two ideas here come from [ibelick/skills](https://github.com/ibelick/skills). The evidence bar comes from `create-design-md`, and the rules-with-numbers come from `extract-taste`. loom stores the results as tokens and YAML rules instead of a DESIGN.md or a taste canvas, and its style guide plays the part of their reference cards.

## 1. Collect evidence, not impressions

Choose the source by what the user has:

| Source | Command | What it can establish |
|---|---|---|
| The product's code | `loom extract <path> --slug <slug>` | Token names, exact values, component ownership, intent written in the repo |
| A live site | `loom extract <url> --slug <slug>`, plus `--dark` for the dark scheme | Rendered values and patterns. Never internal names or intent |
| A DESIGN.md | `loom import <path> --slug <slug>`, or `curl -fsSL <raw-url> \| loom import -` | Its YAML tokens, themes, and Do's and Don'ts |
| A token file or an older system | `loom import <path> --slug <slug>` | Whatever the file holds |
| Nothing yet | `loom init <slug>` | A clean starter to shape by hand |

No `agent-browser`, or you have your own browser tool (Playwright, a browser MCP)? Run the script from `loom extract --print-harvester` in the page and pipe the JSON it returns to `loom extract --from-harvest - --slug <slug>`. For the dark scheme, emulate `prefers-color-scheme: dark` before running it and add `--dark`. The exit-4 error from `loom extract <url>` says the same.

After a DESIGN.md import, finish what the file could not say. Read `notes` in the `--json` output for the values that were left out. Build a recipe for each name in `components` from its entry in `~/.loom/systems/<slug>/DESIGN.imported.md`, whose prose also has layout and elevation guidance that is not in `loom context`. The rules come in as guidance: add `enforce` to one only when it can be checked and the human agrees. A file with only prose is refused; run `loom init <slug>` and write `tokens.css` from what it says.

Code beats a URL whenever both exist. A URL can confirm what renders, but it cannot replace the source. For code formats loom does not parse, follow `extraction.md` and write `tokens.css` yourself.

Before you promote any value to a token or a rule, it needs three proofs:

1. **Observed:** the value is in the code, or computed on the rendered page.
2. **Recurring:** it is shared, or appears for the same role on more than one screen or viewport. A single occurrence is a local style, not a system decision.
3. **Consequential:** it changes what a builder would write.

If any proof is missing, leave the value out. Repetition is not intent, and an accident in one component is not a rule. Record what you could not resolve in the provenance of `~/.loom/systems/<slug>/loom.yaml`; don't guess.

## 2. Name tokens by role

- Use names like `--color-bg`, `--color-ink`, `--color-ink-soft`, `--color-line`, `--color-accent`, `--type-body`, `--radius-control` and `--ease-out`. Never name a token after its source (`--stripe-purple`) or its value (`--gray-500`), unless the product's own code uses that name.
- Every value must be usable CSS. A size token holds a size. Weight and line height go in their own tokens or a trailing comment.
- The de-facto scale beats the declared one. If the screens use 6, 10, 12 and 16 px, those are the spacing steps.
- Rename with `loom rename --token --color-x --color-y --system <slug>`, which rewrites `tokens.css`, `tokens.json` and the recipes together.

## 3. Write rules a capable model would get wrong

Rules go in the system's `loom.yaml` under `rules.do` and `rules.dont`. Keep them few, three to eight, one line each, and give each a number. A rule earns its place only when a good model told "make it look like this" would miss it: an odd weight, a tracking value, a tinted hairline instead of a grey one, a motion ceiling.

```yaml
rules:
  do:
    - id: quiet-hairlines
      text: "Hairlines are 1px ink at 8% alpha, never a grey token."
    - id: tabular-money
      text: "Every amount uses font-variant-numeric: tabular-nums."
      enforce: { kind: require_css_value, prop: font-variant-numeric, pattern: "tabular-nums" }
  dont:
    - id: no-heavy-type
      text: "No font weight above 500, including headings."
    - id: few-inventions
      text: "Invent at most two colors per page; blend existing ones instead."
      enforce: { kind: max_gaps, colors: 2, lengths: 6 }
```

- Give exact numbers for type, colour, borders and timing.
- Describe layout as shares and relations ("one text column, about 45% of the width, set left"), never as coordinates. A rule has to fit a page the source never had.
- Add `enforce:` when the rule is mechanical (`forbid_pattern`, `require_pattern`, `require_css_prop`, `require_css_value`, `forbid_css_prop`, `max_gaps`, `require_legend_sync`). Then `loom check` runs it. Without `enforce:`, the rule is guidance: it reaches authors through `loom context` and critics through `guidanceChecklist`.
- Write the gap policy as rules too. Say what to do for a missing component, a missing spacing step (snap to the scale) and a missing colour (blend an existing token).

## 4. Recipes for the real components

If the product has a component library, copy its key parts (button, input, menu, card, dialog) into `~/.loom/systems/<slug>/components/`, taken from the library's source and built only from the tokens:

- `components.yaml` lists each recipe: `name`, `level` (`page` for a page layout, left out for a component), `title`, `summary` (its first sentence is the rule for when to use it), `source`, `import`, `code`, `root` class, and the `variants`, `sizes` and `states` it covers.
- `<name>.css` uses only `var(--token)` values. It writes each state twice, as the pseudo-class and as a frozen class (`.x-button:hover, .x-button.is-hover`), so the style guide can show every state at once.
- `<name>.html` is a fragment of specimens with no `<style>` or `style=""`.

Then copy the product's page layouts the same way, with `level: page`: the shell with its navigation, the page header, a list, a form and an empty state. Agents that find no page layout invent margins, widths and headers. Make the shell a query container and lay it out with `@container`, so a phone frame on a wide artboard gets the phone layout. `loom init` writes a small set to compare with.

The full format is `docs/components.md` in the loom repo. Recipes stop every artboard from redrawing the button differently. `loom show <slug> --json` and `loom doctor` gate them.

## 5. Compare, pick, bind

1. When the direction is open, extract two to four candidates (`cand-a`, `cand-b`…) from credible references: the product's own site, its competitors, a brand direction.
2. Run `loom gallery cand-a cand-b cand-c` to show them side by side to the human. Refine the winner with `loom open <slug>` (its style guide), renames and rules.
3. Bind it in the project with `loom use <slug>`. From then on `loom context` and `loom check` resolve it there.
4. Check the system against the self-audit in `evaluate-rubric.md` (Part 2). The test is whether a stranger could build on-system without asking a question.

## 6. Keep it honest

Re-extract into a diff, not over the top: `loom diff <slug> --fresh <source>`. Report the delta before changing anything, because hand-tuned tokens may win. Apply with `--apply` only once the human approves, and keep `--write-audit` for the record.
