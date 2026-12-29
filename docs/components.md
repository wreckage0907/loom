# Components — reuse the real parts

Tokens say what values exist; components say what the system is built from. A system can ship **component recipes**: plain HTML/CSS copies of its real components (taken from the component library's source, never invented), built only from its tokens. Artifacts reuse them instead of rebuilding a button every time, and application code uses the real component the recipe names. **Page recipes** do the same for the page around the parts, so agents don't invent margins, widths and headers.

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
  - name: page-shell
    level: page                    # page | component (the default)
    title: Page shell
    summary: "Start every screen here: navigation and one main column."
    root: fui-shell
```

- **Recipe CSS** uses only `var(--token)` values. Interactive states are written twice, as the pseudo-class and as a frozen `is-` class (`.fui-button:hover, .fui-button.is-hover`), so specimens can show every state at once.
- **Specimen HTML** is a fragment with no `<style>` or `style=""`. It may group examples with `loom-specimen-row` / `loom-specimen-label`, which the style guide styles.
- **Guide previews** scope the recipe bundle to the specimens. A standalone `:root` rule applies to each specimen so its custom properties stay available there. Artboards and `loom component --css` keep the original CSS. A rule such as `.dark .fui-button` or `[data-theme="dark"] .fui-button` applies in the dark preview. A rule under `prefers-color-scheme` follows the reader's OS instead. While JavaScript is on, links and forms inside a specimen do nothing.
- **Where they show up:** `loom context` lists them in one line each (name, root class, rule), page recipes under `pages` and the rest under `components`. `loom component <name>` prints one recipe with its variants, real import, CSS and HTML. `loom new` puts the bundle in every artboard. The style guide shows each specimen in full, with the rest of the recipe under **Guidance and code**, in place of its illustrative examples. `loom show` and `loom doctor` gate every recipe with `loom check`.
- Components are optional: a system captured from a live site can stay tokens-only.
- `loom rename` on a token also renames it in the recipe files and in `canvas`.

## Page recipes

A page recipe has `level: page`. It is written like any other recipe and passes the same gate. Agents start a screen from one, fill it with components, and declare a gap when none fits.

- **Cover what every screen repeats:** a shell (navigation and the main column), a page header, a list, a form and an empty state.
- **Follow the shell's width, not the window's.** Make the shell a query container (`container: ui-shell / inline-size`) and use `@container ui-shell (min-width: 768px)`. A phone frame on a wide artboard then gets the phone layout. The condition needs the literal value of a breakpoint token.
- **Set no outer size.** The frame or the app decides the width and height. Use `min-height: 100%`, not `100vh`.
- **Show the parts together.** The shell's specimen holds a header and a list, so an agent sees how they fit.

`loom init` writes a system with five page recipes (`page-shell`, `page-header`, `list`, `form`, `empty-state`) and the two components they use (`button`, `text-field`). They work in both of its themes, at phone and desktop widths. Edit them to fit the product. If you replace the starter's tokens instead of renaming them, for example by extracting over it, update the recipes or delete `components/`. `loom doctor` lists the recipes that no longer pass.

![The starter's page recipes: a list page in the light theme and a form page in the dark theme](images/page-recipes.png)
