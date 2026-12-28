# Components — reuse the real parts

Tokens say what values exist; components say what the system is built from. A system can ship **component recipes**: plain HTML/CSS copies of its real components (taken from the component library's source, never invented), built only from its tokens. Artifacts reuse them instead of rebuilding a button every time, and application code uses the real component the recipe names.

```yaml
# ~/.loom/systems/<slug>/components/components.yaml
version: 1
prefix: fui                        # class prefix the recipes use
canvas: --surface-base             # token painted behind specimens in the style guide
source: { package: frappe-ui, repo: https://github.com/frappe/frappe-ui, ref: c19e3c3 }
components:
  - name: button                   # → button.css + button.html
    title: Button
    summary: "Use for every clickable action. Pick the variant by emphasis."  # first sentence = the rule
    source: src/components/Button/Button.vue
    import: "import { Button } from 'frappe-ui'"
    code: '<Button variant="solid" theme="gray">Save</Button>'
    root: fui-button
    variants: [solid, subtle, outline, ghost]
    sizes: [sm, md, lg, xl, 2xl]
    states: [hover, active, focus, disabled, loading]
    notes: ["Use theme red only for destructive actions."]
```

- **Recipe CSS** uses only `var(--token)` values. Interactive states are written twice, as the pseudo-class and as a frozen `is-` class (`.fui-button:hover, .fui-button.is-hover`), so specimens can show every state at once.
- **Specimen HTML** is a fragment with no `<style>` or `style=""`. It may group examples with `loom-specimen-row` / `loom-specimen-label`, which the style guide styles.
- **Guide previews** scope the recipe bundle to the specimens. A standalone `:root` rule applies to each specimen so its custom properties stay available there. Artboards and `loom component --css` keep the original CSS. A rule such as `.dark .fui-button` or `[data-theme="dark"] .fui-button` applies in the dark preview. A rule under `prefers-color-scheme` follows the reader's OS instead. While JavaScript is on, links and forms inside a specimen do nothing.
- **Where they show up:** `loom context` lists them in one line each (name, root class, rule). `loom component <name>` prints one recipe with its variants, real import, CSS and HTML. `loom new` puts the bundle in every artboard. The style guide shows each specimen in full, with the rest of the recipe under **Guidance and code**, in place of its illustrative examples. `loom show` and `loom doctor` gate every recipe with `loom check`.
- Components are optional: a system captured from a live site can stay tokens-only.
