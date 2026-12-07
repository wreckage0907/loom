# Exit codes and the agent contract

| Code | Meaning |
|---|---|
| `0` | pass / success |
| `1` | check or rule violation |
| `2` | usage, YAML schema, or config error |
| `3` | missing system, file, or binding |
| `4` | external tool failure (`agent-browser`, browser open) |

Every error also prints a `fix:` hint. In agent loops, always pass `--json`: success payloads are stable per command, and failures are a stable envelope on stdout so `jq` can parse both:

```json
{
  "ok": false,
  "error": {
    "kind": "not_found",
    "exitCode": 3,
    "message": "no system selected for `/path/to/repo`",
    "fix": "Run `loom use <slug>` in this project, or pass `--system <slug>`."
  }
}
```

Check reports include `ok`, `mode`, `violations` (`rule`, `line`, `prop`, `value`, `message`, `fix`), `gaps_used`, `stats`, and `guidanceChecklist`. Start every authoring task with `loom context --json`; finish with `loom check <file> --json` and require exit `0`.
