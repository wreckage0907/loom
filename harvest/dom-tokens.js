// harvest/dom-tokens.js — the in-page token harvester.
// Run it in the page with any browser tool: `loom extract <url>` pipes it to
// `agent-browser eval --stdin`; elsewhere use Playwright's page.evaluate, a
// DevTools console, or an agent's browser tool, and pipe the JSON it returns
// to `loom extract --from-harvest - --slug <slug>`. Emulate a dark colour
// scheme first and add `--dark` to harvest the dark theme.
// Tallies computed styles ACROSS THE WHOLE DOM in-page and returns compact
// frequency maps — the agent never sees per-element styles, only counts.
// Output is JSON (few KB): 8 maps capped at 40 entries each, sorted by count.

(() => {
  const CAP = 40;
  const tally = (m, k) => {
    if (!k) return;
    m[k] = (m[k] || 0) + 1;
  };
  const top = (m) =>
    Object.entries(m)
      .sort((a, b) => b[1] - a[1])
      .slice(0, CAP);
  const isTransparent = (c) => c === "rgba(0, 0, 0, 0)" || c === "transparent";
  const fam = (s) =>
    s
      .split(",")
      .map((x) => x.trim().replace(/^['"]|['"]$/g, ""))
      .filter(Boolean)
      .slice(0, 2)
      .join(", ");

  const colors = {};
  const fonts = {};
  const fontSizes = {};
  const fontWeights = {};
  const radii = {};
  const spacing = {};
  const shadows = {};
  const motions = {};
  const tags = {};
  let elements = 0;

  for (const el of document.querySelectorAll("*")) {
    elements++;
    const tag = el.tagName.toLowerCase();
    if (tag === "button" || tag === "a" || tag === "input" || tag === "select" || tag === "h1" || tag === "h2" || tag === "h3" || /^h[4-6]$/.test(tag)) {
      tally(tags, tag);
    }
    const cs = getComputedStyle(el);

    // colors — the visible surface vocabulary
    if (!isTransparent(cs.backgroundColor)) tally(colors, cs.backgroundColor);
    if (!isTransparent(cs.color)) tally(colors, cs.color);
    if (!isTransparent(cs.borderTopColor)) tally(colors, cs.borderTopColor);

    // type
    tally(fonts, fam(cs.fontFamily));
    if (cs.fontSize !== "0px") tally(fontSizes, cs.fontSize);
    tally(fontWeights, String(parseInt(cs.fontWeight, 10) || 400));

    // shapes
    const r = cs.borderTopLeftRadius;
    if (r && r !== "0px") tally(radii, r);

    // spacing — paddings, margins, gaps (0 is structurally safe noise; skip)
    if (cs.paddingTop !== "0px") tally(spacing, cs.paddingTop);
    if (cs.marginTop !== "0px") tally(spacing, cs.marginTop);
    if (cs.marginBottom !== "0px") tally(spacing, cs.marginBottom);
    if (cs.columnGap !== "normal" && cs.columnGap !== "0px") tally(spacing, cs.columnGap);

    // elevation
    if (cs.boxShadow && cs.boxShadow !== "none") tally(shadows, cs.boxShadow);

    // motion
    if (cs.transitionDuration && cs.transitionDuration !== "0s") tally(motions, cs.transitionDuration);
  }

  return JSON.stringify({
    meta: {
      url: location.href,
      title: document.title,
      viewport: `${window.innerWidth}x${window.innerHeight}`,
      colorScheme: getComputedStyle(document.documentElement).colorScheme || "normal",
      elements,
      tags,
      harvestedAt: new Date().toISOString(),
    },
    colors: top(colors),
    fonts: top(fonts),
    fontSizes: top(fontSizes),
    fontWeights: top(fontWeights),
    radii: top(radii),
    spacing: top(spacing),
    shadows: top(shadows),
    motions: top(motions),
  });
})()
