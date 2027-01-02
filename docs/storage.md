# Storage — `~/.loom/`

```text
~/.loom/
├── loom.yaml                      # global SOT: viewer defaults, check mode,
│                                  #   global Do/Don't rules, repo → system bindings
├── cache/harvests/                # saved harvest JSON, from agent-browser or --from-harvest
├── cache/gallery/                 # generated comparison pages
├── artifacts/<kind>/              # kind ∈ artboard | doc | diagram | other
│   ├── <name>.html                #   the page
│   └── <name>.yaml                #   its sidecar (below)
└── systems/<slug>/
    ├── loom.yaml                  # system SOT: metadata, provenance, rules
    ├── tokens.css                 # canonical custom properties (light + dark)
    ├── tokens.json                # machine index (values, categories, frequencies)
    ├── style-guide.html           # rendered style guide
    ├── DESIGN.imported.md         # after `loom import DESIGN.md`: the file as it was, the baseline for `loom diff`
    ├── components/                # optional page and component recipes
    │   ├── components.yaml        #   manifest: name, level, rule, real import, variants…
    │   ├── <name>.css             #   recipe CSS, token values only
    │   └── <name>.html            #   specimen: every variant × size × state
    ├── screenshot.png             # provenance capture from extract
    ├── artifacts/<name>.html      # legacy artboards (listed in place; new ones go to artifacts/artboard/)
    ├── critic/                    # adversarial debate briefs + verdicts
    └── evaluations/               # rubric scorecards
```

System resolution: `--system <slug>` → `LOOM_SYSTEM` env → longest-prefix match of `$PWD` against `bindings` in `~/.loom/loom.yaml`. Set `LOOM_HOME` to move the whole store (used by tests and CI).

## After editing tokens.css

`tokens.css` is the source of truth. Loom writes the on-disk `tokens.json` mirror when it creates, extracts or imports a system. A web harvest can include categories, frequencies and source metadata that CSS alone cannot reproduce. Editing CSS does not update this snapshot.

Run `loom open <slug> --regenerate --no-open` to refresh the guide without touching either token file. To get a current machine-readable index, run `loom context <slug> --full --json` and read its `tokens` field. Save that output to a separate file if needed; do not redirect it into `tokens.json`. Reading context never recreates a missing mirror or overwrites harvest data.

## Artifact sidecar

`loom new` writes the sidecar. Unknown keys are rejected.

```yaml
title: Checkout, three states     # required, one line, at most 200 characters
kind: artboard                    # required: artboard | doc | diagram | other (must match the directory)
label: moodboard                  # required for `other`, rejected for every other kind; 1-40 characters
project: /Users/me/work/shop      # optional absolute path: the project the artifact was made for
system: penny                     # optional: `loom check` gates the page against this system
created: 2026-12-07T10:00:00Z     # required, RFC 3339
```
