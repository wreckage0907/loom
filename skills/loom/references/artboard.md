# Artboards

An artboard shows an app's screens as phone or desktop frames on a neutral canvas, built from **one** system's tokens and gated against it. `examples/tasks-artboard.html` is a complete one to copy structure from: a to-do app on the starter system `loom init` writes, built from its page recipes. It has three phone screens and one desktop screen, and declares the one part that has no recipe.

## Before the first frame

1. Read the app, not screenshots of it. That means its routes and pages, its shared components, its formatting helpers (currency, dates, pluralisation) and the states each screen handles.
2. Pick the three to five screens that matter, and ask the human if it is unclear which.
3. Resolve the system. Use `loom context --json` for the bound one, or `loom context <slug> --json`. If there is none, make one first (`design-system.md`).

## Scaffold, then fill

```bash
loom new artboard checkout --system penny --title "Checkout · current" --json
```

The scaffold already holds everything the gate needs: the system's tokens, the component recipe CSS, the chrome gap manifest, two phone frames, a `desktop` class for wide ones, a source-mapping line and a legend. Fill the frames at the returned `path`.

- **Start each screen from a page recipe.** The index (`loom context --json`) lists them under `pages`. Copy the shell from `loom component <name> --html`, then put the header and a list, form or empty state inside it. Don't invent page margins, widths or headers. If the system has no page recipe, or none fits, build the layout from its tokens, mark it `/* gap: no page recipe for … */` and say so in the legend.
- **Fill it with components.** When the index lists a button, input, menu or dialog, copy its markup from `loom component <name> --html` and keep its classes. Hand-roll a part only when no recipe fits, and say so in the legend.
- **Tokens only.** Take names from the index and values from `loom context --tokens <group> --json`. Every colour, size, space, radius and shadow is `var(--token)`, an alpha blend of a token, or a `/* gap: why */` value echoed in the legend. Don't swap in another system's palette.
- **Faithful when capturing.** Use the real labels, real formatting rules and internally consistent sample data: totals equal the rows, and locale grouping is the same everywhere.
- Gate the page with `loom check artboard/checkout --json` until it exits `0`.

## Canvas conventions

- **Chrome stays separate.** The canvas around the frames uses loom's neutral dark chrome, which is declared in the gap manifest. Nobody should mistake it for the system.
- **Frames:** one `<section class="frame">` per screen or variant. The label bar reads `NN · Screen · route · theme`, with a source-mapping line beneath it (`app/checkout/page.tsx · CartSummary · PayButton`).
- **Shells:** `.phone` is 390×844 and `.desktop` is 1280×800. Each holds a `.screen` that scrolls and has no padding of its own, so the page recipe decides the margins.
- **Themes:** put the system's dark selector on a frame (`class="phone dark"` for `.dark`, `data-theme="dark"` for `[data-theme="dark"]`) to show both themes on one board.
- **Groups:** when a board compares parts rather than screens, give each group the same dashed border and a plain title above it. This idea comes from ibelick's `component-canvas`.
- **Legend:** list the tokens in play with their roles, the deliberate decisions worth keeping, and every gap invention.

## Flows

**Capture (the current state).** Build one frame per chosen screen. Add a light or dark twin of the main screen if the app has both themes.

**Variants (proposals).** Keep frame 01 as **Current**, unchanged, so the comparison stays honest. Add two or three proposal frames, each labelled with its one idea (`02 · Home · spending first`). Align matching details so differences show without hunting. Compare one thing at a time: if a frame changes the layout, it keeps the copy and data the same. Proposals stay on the tokens unless the human asks for a new direction.

**Across systems ("these screens on penny and frappe-ui").** An artboard belongs to one system, so make one per system, with the same screens, frame order, copy and data:

```bash
loom new artboard checkout-penny --system penny --title "Checkout · penny"
loom new artboard checkout-frappe --system frappe-ui --title "Checkout · frappe-ui"
```

Gate each against its own system. Run `loom gallery penny frappe-ui` to compare the systems themselves. The human compares the boards from the menu, where they sit together under the project.

**Critique.** Gate the page first. Then hand the artboard to a fresh session with no history, using `critique-rubric.md` for a single cold pass or `critic-prompts.md` for the advocate, attacker and decider debate. Ask for findings as `Frame · element · P0/P1/P2 · what · why · fix`, ending with the three highest-leverage changes. Respect the legend's deliberate decisions. If the human wants the findings visual, make them a new artboard (`checkout-critique`) with callouts or before/after frames.

Apply a direction to the real app's code only when the human asks.
