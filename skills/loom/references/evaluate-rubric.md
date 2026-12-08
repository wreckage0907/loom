# Evaluate — principles-based scoring, with sources

Not opinion: a scored audit against frameworks that survived decades of
real-world use. Two targets, both run by the agent (there is no `evaluate`
subcommand):

- **Artifact evaluation** — score a generated design (landing page,
  artboard, prototype).
- **Design-system self-audit** — audit the system itself, to keep
  perfecting local design tooling.

## Part 1 — Artifact evaluation

Run the conformance check first (`loom check <artifact> --json`); it is a
**gate**: off-token values must be fixed or legend-declared before scores
mean anything (a 4.9 that breaks its own system is a 4.9 of the wrong design).

Then score each category **0–5** from the actual artifact code. Anchors:

- **0** — broken/absent · **1** — failing, hurts users now · **2** — weak,
  visible friction · **3** — acceptable, no active harm · **4** — strong,
  deliberate · **5** — exemplary, screenshot-worthy

| # | Category (source) | What earns points |
|---|---|---|
| 1 | **Visibility of system status** (Nielsen heuristic 1, nngroup.com/articles/ten-usability-heuristics) | Feedback for every action; loading/progress states; the design shows *what just happened / is happening* |
| 2 | **Match with the real world & task fit** (heuristic 2) | Speaks the user's language, not the system's; money framed the way users think; realistic sample data; no internal jargon shown to end users |
| 3 | **User control, error prevention & recovery** (heuristics 3, 5, 9) | Exits/undo, destructive-action confirmation, input constraints, recognizable-error messages with recovery steps |
| 4 | **Consistency & standards** (heuristic 4 + system conformance) | One component = one rendering; platform conventions respected; all values token-traced (the gate) |
| 5 | **Recognition over recall** (heuristic 6) | Options visible, not remembered; nav labels match destinations; affordances look like what they do |
| 6 | **Flexibility & efficiency** (heuristic 7) | Primary tasks reachable in minimal steps; responsive across breakpoints; shortcuts/bottom-nav where the platform expects them |
| 7 | **Aesthetic & minimalist design** (heuristic 8; Material Design 3 foundations, m3.material.io/foundations) | Hierarchy in <1s scan; one clear primary action per view; noise removed; type/spacing rhythm deliberate |
| 8 | **Accessibility** (WCAG 2.2, w3.org/WAI/standards-guidelines/wcag; M3 accessibility, m3.material.io/foundations/designing) | Body text ≥4.5:1, large ≥3:1 on its actual background; targets ≥44px (≥24px minimum); meaning never color-only; real heading structure; focus visible; keyboard operable |
| 9 | **Data & content integrity** (domain) | Totals consistent with rows; locale grouping everywhere; tabular figures in columns; claims match what the product actually ships |

Write the report as a doc artifact so the human finds it in `loom`, piping the
markdown on stdin so no file lands in their repo:
`loom new doc evaluate-<artifact-stem> --title "<title>" --from - --json`.
(If the human keeps evaluations beside the system instead,
`~/.loom/systems/<slug>/evaluations/<artifact-stem>.md` is the place.)

```markdown
## Evaluation: <artifact>
Gate: conformance <pass|fail> · Date · Model(s)

| # | Category | Score | Evidence (element → why) |
|---|---|---|---|
**Total: NN/MM judged** — the sum over the categories you actually scored,
as a percentage: ≥85% exemplary · 65–84% strong · 50–64% acceptable ·
<50% rework.

### Scores justified in one line each (no evidence, no score)
### Three highest-leverage improvements (with the category each lifts)
```

Heuristic 10 (help & documentation) is deliberately not a category of its
own: static artifacts rarely demonstrate live help. Inline help, hints
and empty-state guidance are judged under categories 2 (task fit) and 9
(content integrity) — say so if asked.

Score honestly — a padded score steals the tool's whole purpose. If a
category can't be evaluated from the artifact (e.g. states not shown), say
so and exclude it from **both** the total and the denominator, noting
what input would resolve it.

## Part 2 — Design-system self-audit

Audits `~/.loom/systems/<slug>/` so the tooling itself keeps
improving. Start with `loom show <slug> --json` and `loom check` on the
style guide, then read the tokens and `loom.yaml` directly. Checklist-style
(shape borrowed from designsystemchecklist.com,
founded on public systems like Material, IBM Carbon, Ant). Every item ends
**pass / fail / can't tell**, with the evidence, and failures get a fix.

1. **Tokens as data** — tokens.css/tokens.json complete and mutually
   consistent; values verbatim from source; provenance names source + revision.
2. **Color** — semantic roles (not just raw hex); alpha composites documented;
   dark/secondary theme: exists, or its absence is a documented decision.
3. **Type** — scale steps only; family + line-heights recorded; outliers
   quarantined with a rule.
4. **Spacing & layout** — de-facto scale recorded; grid/breakpoint
   conventions stated; radius + elevation scales documented.
5. **Components** — inventory by real code name with do/don't; gap rules
   cover the silent areas; gap rules verified against source
   (extraction hallucinates — re-grep before trusting).
6. **Documentation** — style-guide.html renders every token + component;
   legend conventions; a stranger (fresh agent) can generate on-system
   without asking questions — if they can't, that's a fail.
7. **Freshness** — Provenance date in `loom.yaml` vs source's last change to theme files;
   re-extract if stale (Flow: update).

Output as a doc artifact (`loom new doc audit-<slug> --title "<title>" --from - --json`,
markdown on stdin) or at `~/.loom/systems/<slug>/AUDIT.md`, with a total
(pass/fail per section) and the ordered fix list. Re-run after fixes;
the audit is how the tooling gets better over time, not a one-time badge.
