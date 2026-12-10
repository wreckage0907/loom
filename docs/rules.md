# YAML rules and the gate

## YAML rules

Both global and per-system config are YAML. loom ships one builtin deterministic rule: every `/* gap: ... */` value must appear in the visible legend.

```yaml
# ~/.loom/loom.yaml
version: 1
viewer:
  default: browser              # browser | ask
check:
  mode: strict                  # strict | lenient
  root_em_px: 16
bindings:
  /Users/you/projects/penny: penny
rules:
  do:
    - id: plain-html-zero-build
      text: "Single-file plain HTML with inline CSS and inline SVG; no external CDNs."
      enforce: { kind: forbid_pattern, scope: html, pattern: "<script[^>]+src=|cdn\\.tailwindcss|unpkg\\.com" }
  dont:
    - id: no-unbounded-flex-overflow
      text: "Never omit min-width: 0 on grid/flex children with truncating rows."
```

A per-system `~/.loom/systems/<slug>/loom.yaml` adds rules and can disable inherited ones by id:

```yaml
version: 1
slug: penny
name: Penny Personal Finance
source:
  type: import
  origin: ~/.design-studio/penny
rules:
  disable: []
  do:
    - id: tabular-figures
      text: "font-variant-numeric: tabular-nums on all currency amounts."
      enforce: { kind: require_css_value, prop: font-variant-numeric, pattern: "tabular-nums" }
  dont:
    - id: no-status-rainbow
      text: "Don't invent status badge colors; use existing ink and surface tokens."
      enforce: { kind: max_gaps, colors: 2, lengths: 4 }
```

- **Deterministic rules** have `enforce:` and run inside `loom check`: `forbid_pattern`, `require_pattern`, `require_css_prop`, `require_css_value`, `forbid_css_prop`, `max_gaps`, `require_legend_sync`.
- **Guidance rules** have no `enforce:`; they enter `loom context` before HTML is written and appear in `check --json` as `guidanceChecklist` for critic review.
- **Merge order:** builtin → global → system. Same `id` overrides per field; `disable: [id]` suppresses; duplicate ids within a layer are a config error.

## The gate: `loom check`

`loom check <file> --json` parses `<style>` blocks, `style=""` attributes, SVG `fill`/`stroke`, and inline `<script>` style writes, then checks every color and length against the system's pools:

- prefix-agnostic value pools (any `--*` token counts, not just `--color-*`);
- local custom-property definitions and `var()` fallbacks;
- undefined `var(--missing)` references;
- inline `<script>` style writes, turned into declarations: `<expr>.style.<camelProp> = '<value>'` (including `+=`), `<expr>.style.setProperty('<prop>', '<value>')`, `.style.cssText = '<css>'` and `setAttribute('style', '<css>')`. Only a plain single-line string literal that is the whole assigned value is checked; concatenation, runtime-built values, template literals, and styles set through other APIs such as `classList` or stylesheets are not. A value continued on the next line with an operator (a `'#f00'` followed by a newline and `+ x`, `.trim()` or `(fn)()`) is not traced either. Two further limits: telling a regex literal from division is a heuristic, so a style write after certain `)` or `}` forms may be missed, and inline event-handler attributes such as `onclick="this.style.color='#f00'"` are not scanned. A `.style` write is matched by shape, so a plain object's `obj.style.color = 'red'` is checked like a DOM write. Script bodies with a non-JavaScript `type` essence (JSON, templates, import maps) are data and are not scanned; MIME parameters are ignored, so `text/javascript;charset=utf-8` is still script. Script writes are declarations, so `--lenient` treats them like other declarations (literals checked, `var()` trusted) rather than skipping them as it does media conditions;
- legend cross-check for `/* gap: ... */` values;
- `px`, `rem` and `em` lengths inside `@media` and `@container` conditions, including range syntax (`400px <= width <= 700px`), against the union of the system's length pools; a zero length is exempt; `var()` cannot be used in a condition, so each breakpoint must be the literal value of a system length (an off-scale one is `off-system-length` with `prop: "@media"` or `"@container"`), with `em`/`rem` converted by `check.root_em_px`, and the fix lists the system's breakpoint scale (a `-` or `_` separated name part of `screen`, `breakpoint` or `bp`, as in `--screen-md` or `--bp-lg`; up to the 6 closest to the value, ascending) and offers using one of them, adding a breakpoint token, or declaring a gap, otherwise it asks for a token; `--lenient` skips it;
- structural zeros and `COLOR_SKIP_PROPS` (`font-family`, `content`, animation names);
- the merged YAML rules.

A value passes if it traces to a token, is an alpha blend of a token color, or is gap-declared with a matching legend entry. `--lenient` preserves legacy behavior (zeros pass, local definitions trusted, no legend requirement). Exit `0` means clean.
