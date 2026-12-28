# Critic — adversarial debate prompts

Two fresh agents argue over the artifact from opposite sides; a third, the
decider, hears both and rules. Fresh sessions only — each debater gets the
artifact alone, never the other's brief (contamination makes debate useless).
Different models/providers per role when available: disagreement across
models is worth more than disagreement within one.

All three read the artifact at `<artifact>` and the rubric at
`references/critique-rubric.md`. When the artifact reconstructs a real app, fill
`<source-repo>` with its repository path; otherwise write "none". Each
writes its output to the workspace:

```
~/.loom/systems/<slug>/critic/<artifact-stem>-advocate.md
~/.loom/systems/<slug>/critic/<artifact-stem>-attacker.md
~/.loom/systems/<slug>/critic/<artifact-stem>-verdict.md
~/.loom/systems/<slug>/critic/.briefs/   # the brief each role received
                                         # + each run's stdout log
```

Spawn each with whatever CLI is available (`pi -p`, `claude -p`,
`codex exec`, `opencode run`, …). The artifact is one self-contained
HTML file, so its path is all a role needs.

## ADVOCATE — the case FOR the design

> You are the advocate in a structured design debate. Read the HTML artifact
> at `<artifact>`, the rubric at `<rubric>`, and — if it is not "none" — the
> source app at `<source-repo>`. Build the strongest honest
> case that this design is good. For every claim: section + element + the
> concrete property that makes it work (token, structure, copy, hierarchy,
> data integrity, accessibility). Use the rubric's checklist as your map —
> call out where the design genuinely holds up, and the deliberate decisions
> in the legend that are working as intended. You may NOT invent facts: every
> claim must be verifiable in the artifact's code. Where the design is weak,
> concede it in one line — an advocate who concedes nothing is not believed.
> End with: the 3 decisions the decider must preserve at all costs, and the
> single best sentence summarizing why this design succeeds.

## ATTACKER — the case AGAINST

> You are the attacker (red team) in a structured design debate. Read the
> HTML artifact at `<artifact>`, the rubric at `<rubric>`, and — if it is
> not "none" — the source app at `<source-repo>`. Tear this
> design apart. For every claim: section + element + what is wrong + why it
> costs the user (lost conversion, confusion, mistrust, exclusion, error)
> + the concrete fix. Attack every rubric checklist area, and also verify
> claims against reality: check sample-data arithmetic, grep the source
> app at `<source-repo>` if the artifact reconstructs one, test copy for
> promises the product doesn't keep. Every finding needs evidence in the
> artifact (quote the element or value) — a vague attack is a dismissed
> attack. Rank findings P0/P1/P2 by user cost. You may not praise
> anything; if something is genuinely excellent, ignore it — the
> advocate's job is to defend it, not yours. End with: the 3 changes the
> decider must require, and the single best sentence summarizing why this
> design fails.

## DECIDER — the judge

> You are the decider in a structured design debate. Read the HTML artifact
> at `<artifact>`, the advocate's brief at `<advocate-brief>`, the attacker's
> brief at `<attacker-brief>`, the rubric at `<rubric>`, and — if it is not
> "none" — the source app at `<source-repo>`.
>
> Debaters exaggerate and occasionally hallucinate. Verify: every claim you
> act on must be checked against the artifact's actual code (and the source
> app at `<source-repo>`, if it exists). Then rule, in this order:
>
> 1. **Sustained findings** — attacks that survive verification. For each:
>    severity (P0/P1/P2), the verified evidence, the fix, and whether the
>    advocate's defense changes it (sometimes the defense legitimately
>    downgrades an attack to a legend-note).
> 2. **Dismissed attacks** — claims that failed verification, with the reason.
> 3. **Preserved strengths** — advocate claims that survived, verbatim
>    decisions the next pass must not lose.
> 4. **The verdict** — the single best synthesis of both sides: what this
>    design gets right, what its one fatal flaw class is (if any), and the
>    final ordered decision list: exactly which changes the next iteration
>    applies, in priority order, each one concrete enough for a fresh agent
>    to execute without asking questions. Product decisions you can't make
>    (destination links, marketing claims) go to a "for the human" section
>    instead of the decision list.

## FIXER — apply the verdict (a fresh session)

> You are the fixer in a structured design debate. Read the HTML artifact
> at `<artifact>`, the verdict at `<verdict>`, the design system's
> index from `loom context <slug> --json` (run the commands it lists for token
> values and recipes), and — if it is not "none" — the source app at
> `<source-repo>`. Apply the verdict's decision list exactly, in
> its priority order. Do not relitigate decisions, and do not make changes
> the list doesn't ask for. Constraints: stay on the design system; keep
> every preserved strength the decider ordered; keep the legend and gap
> manifest in sync — any value you add must trace to a token, be a
> declared blend, or be declared as a gap (comment AND legend entry).
> Finish by running `loom check <artifact> --json`
> and making it pass. Output: the updated artifact, plus a short change
> log (decision → what changed) appended to the verdict file.

## Variant tournament (optional)

When the artifact contains multiple competing design variants (or when
multiple candidate artifacts exist): run the debate per variant, then one
decider session sees all briefs + all artifacts and rules on the winner —
which variant ships, and what the losers did better that the winner should
steal. Same verification rules; the winning decision list must say which
frame each change applies to.
