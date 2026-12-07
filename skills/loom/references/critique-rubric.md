# Design critique rubric — review cold, as a senior product designer

Score findings; don't pad. Respect the artifact's legend: deliberate
decisions and gap inventions marked there are constraints, not findings.

## Severity

- **P0 — broken**: unusable flow, unreadable contrast, data misrepresented.
- **P1 — costly**: friction on a primary task, misleading hierarchy, missed state.
- **P2 — polish**: inconsistency, spacing, microcopy, minor affordance gaps.

## System conformance (check first)

- Does every color/size/radius trace to a named token (or a legend-declared gap)?
- Same component rendered identically wherever it appears?
- One spacing rhythm, one radius scale, one type scale across the artifact?
- Gap inventions documented in the legend, not silent?

## Hierarchy & scanning

- Is the single most important number/action obvious in <1 second?
- Does visual weight match user priority? Sections distinguishable without
  reading every label?

## Primary tasks

- Identify the top 2–3 tasks the design serves. How many taps/scrolls to each?
- Primary action reachable one-handed (bottom half of a 390×844 frame)?
- Touch targets ≥44px; ≥8px between adjacent targets?

## Data integrity (finance/number-heavy work)

- Signs unambiguous without color? Locale grouping consistent everywhere?
- Tabular figures in columns? Totals consistent with visible rows?

## States

- Empty / loading / error designed — or only the happy path?
- Destructive actions confirmed? Long text: truncation vs wrapping decided
  per element?

## Navigation

- Current location obvious; escape route from every depth?
- Nav labels match page titles; primary nav item earns its slot?

## Accessibility

- Contrast: body ≥4.5:1, large text ≥3:1, in BOTH themes if present.
- Meaning never carried by color alone; reading order matches visual order;
  headings are real headings.

## Output format

Per finding: `Frame/section · element · P0/P1/P2 · what · why · concrete fix`.
End with the **3 highest-leverage changes**, each with expected user impact.
If a section is genuinely good, say so in one line — don't invent findings.
