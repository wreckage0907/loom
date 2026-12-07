# Diagrams

A diagram is one page that draws how something works: a state machine, a component or service map, a sequence, a data flow, a dependency graph. Draw it in inline SVG with no libraries, so it opens anywhere and never breaks.

## Trace first, draw second

The diagram is only as true as its source. Before drawing:

1. Find the real definition: the enum and its transition function, the reducer, the workflow config, the router, the service clients. Read the code; don't infer it from names.
2. Write down the full set of nodes and edges, each edge with its trigger or guard and the `file:line` it comes from. States that can't be reached and transitions that aren't handled are findings: draw them, marked, and say so.
3. Pick one question the picture answers ("how does an order move from cart to delivered?"). Leave out whatever doesn't serve it, and if a second question needs a second picture, make a second diagram.

## Build it

```bash
loom new diagram order-states --title "Order states" --json      # blank page, filed under this project
loom new diagram order-states --from page.html --force --json     # store or replace a page you wrote
```

- **Layout.** Use a `viewBox` with a fixed grid of nodes, spaced evenly. The happy path runs left to right, exceptions branch below, and nothing crosses unless it has to. Keep the canvas under about 1200 units wide, so the whole diagram fits without scrolling.
- **Encoding.** Use one shape per node type and one stroke style per edge type, with labels on the edges. Mark terminal states with a double border, and the entry state with a dot and an arrow. Never let colour alone carry meaning.
- **Text** belongs in `<text>`, not paths, so it stays selectable and searchable.
- **Source map.** Under the drawing, add a caption naming the files and symbols it was traced from, and a short key.
- **Themes.** Use `color-scheme: light dark` with `prefers-color-scheme`, or wear a system: pass `--system <slug>` and the scaffold inlines its tokens. Then gate the page with `loom check diagram/<name> --json`.
- **Interactivity** is optional. A `<title>` inside each node gives a hover tooltip for free. Keep any script inline and small.

## Example: a state machine

```html
<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Order states</title>
<style>
:root { color-scheme: light dark; --bg: #fafafa; --ink: #1d1d1f; --soft: #6e6e73; --line: #c7c7cc; --accent: #0a7aff }
@media (prefers-color-scheme: dark) { :root { --bg: #161618; --ink: #f2f2f7; --soft: #98989d; --line: #3a3a3c; --accent: #4aa3ff } }
* { box-sizing: border-box }
body { margin: 0; padding: 32px; background: var(--bg); color: var(--ink); font: 14px/1.5 system-ui, sans-serif }
svg { width: 100%; max-width: 860px; height: auto }
.node rect { fill: none; stroke: var(--ink); stroke-width: 1.5 }
.node.end rect.outer { stroke-width: 1 }
.node text { fill: var(--ink); font-size: 13px; text-anchor: middle; dominant-baseline: middle }
.edge { fill: none; stroke: var(--soft); stroke-width: 1.5; marker-end: url(#arrow) }
.edge.error { stroke-dasharray: 5 4 }
.label { fill: var(--soft); font-size: 11px; text-anchor: middle }
#arrow path { fill: var(--soft) }
.start { fill: var(--accent) }
figcaption { color: var(--soft); max-width: 860px }
</style>
</head>
<body>
<h1>Order states</h1>
<figure>
<svg viewBox="0 0 860 240" role="img" aria-labelledby="t">
  <title id="t">Order lifecycle: draft, placed, paid, shipped, delivered; placed orders can be cancelled and paid orders refunded.</title>
  <defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 10 5 0 10z"/></marker></defs>

  <circle class="start" cx="14" cy="60" r="6"/>
  <path class="edge" d="M20 60 H38"/>

  <g class="node"><rect x="40" y="38" width="120" height="44" rx="8"/><text x="100" y="60">Draft</text><title>OrderState::Draft</title></g>
  <g class="node"><rect x="210" y="38" width="120" height="44" rx="8"/><text x="270" y="60">Placed</text></g>
  <g class="node"><rect x="380" y="38" width="120" height="44" rx="8"/><text x="440" y="60">Paid</text></g>
  <g class="node"><rect x="550" y="38" width="120" height="44" rx="8"/><text x="610" y="60">Shipped</text></g>
  <g class="node end"><rect class="outer" x="720" y="34" width="128" height="52" rx="11"/><rect x="724" y="38" width="120" height="44" rx="8"/><text x="784" y="60">Delivered</text></g>
  <g class="node end"><rect class="outer" x="206" y="156" width="128" height="52" rx="11"/><rect x="210" y="160" width="120" height="44" rx="8"/><text x="270" y="182">Cancelled</text></g>
  <g class="node end"><rect class="outer" x="376" y="156" width="128" height="52" rx="11"/><rect x="380" y="160" width="120" height="44" rx="8"/><text x="440" y="182">Refunded</text></g>

  <path class="edge" d="M160 60 H208"/><text class="label" x="185" y="50">place</text>
  <path class="edge" d="M330 60 H378"/><text class="label" x="355" y="50">pay</text>
  <path class="edge" d="M500 60 H548"/><text class="label" x="525" y="50">ship</text>
  <path class="edge" d="M670 60 H718"/><text class="label" x="695" y="50">deliver</text>
  <path class="edge error" d="M270 82 V154"/><text class="label" x="296" y="122">cancel</text>
  <path class="edge error" d="M440 82 V154"/><text class="label" x="466" y="122">refund</text>
</svg>
<figcaption>Traced from <code>src/orders/state.rs</code> (<code>OrderState</code>, <code>transition</code>). Solid edges are the happy path, dashed edges are exits, and double borders are terminal states.</figcaption>
</figure>
</body>
</html>
```

Store it with `loom new diagram order-states --from page.html`. It then sits under Diagrams in the human's menu, filed under the project it was traced from.
