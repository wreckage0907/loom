# Skills

The binary is the product. One skill, `skills/loom`, teaches agents to author every kind of artifact with it.

| File | What it covers |
|---|---|
| `SKILL.md` | The artifact model, the agent contract, the gate-first verification loop, a recipe per request, and the command list |
| `references/design-system.md` | Gathering evidence, naming tokens by role, rules with numbers, recipes, comparing candidates, re-extracting |
| `references/extraction.md` | Reading tokens by hand from Compose, Flutter, Tailwind and CSS codebases |
| `references/artboard.md` | Capture, variants, the same screens on several systems, critique, canvas conventions |
| `references/doc.md` | Markdown rendered as a doc page |
| `references/diagram.md` | Tracing a state machine or architecture from code and drawing it in inline SVG |
| `references/critique-rubric.md`, `references/critic-prompts.md` | A cold critique, and an advocate, attacker and decider debate |
| `references/evaluate-rubric.md` | Principles-based scoring of an artifact, and a self-audit of a system |
| `examples/tasks-artboard.html` | A complete artboard: a to-do app on the `loom init` starter system, built from its page recipes. Three phone screens and one desktop screen, gated strict |

```bash
cp -r skills/loom ~/.agents/skills/      # or your harness's skills directory
```

The skill borrows techniques from [ibelick/skills](https://github.com/ibelick/skills): the evidence bar of `create-design-md`, the rules-with-numbers of `extract-taste`, and the group layout of `component-canvas`.

Before 0.4, loom shipped separate `design` and `artboard` skills. Their content now lives in `skills/loom`, so delete old copies from your skills directory.
