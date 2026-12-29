# Docs

A doc is markdown rendered as one readable page: a design note, an onboarding guide, a decision record, a project write-up. loom renders CommonMark with tables, footnotes, strikethrough and task lists into a self-contained page with a readable measure.

```bash
loom new doc onboarding --from notes.md --json            # from a file
some-command | loom new doc changelog-digest --from - --json   # from stdin
loom new doc onboarding --from notes.md --force --json    # re-render after editing the markdown
```

- **Title.** It defaults to the first `# heading`, then a title-cased name. Pass `--title` to override it.
- **Project.** It defaults to the git root of the cwd. File a doc about another project with `--project <dir>`.
- **Where the markdown lives.** Write the source into the scratch or temp directory, not the user's repo, unless they asked for the file there. The rendered page in `~/.loom` is the artifact. Keep the source if you expect to revise it.
- **Write for the reader who opens it from the menu cold.** Open with what it is and who it is for. Use headings a reader can scan, tables for comparisons, and fenced code with the language named. Link to files by repo-relative path.
- **Styling.** A doc wears loom's neutral reading style, not a design system, and is not gated. If it must look on-system, write the page as HTML with the tokens from `loom context --json` (names) and `--tokens <group>` (values), then store it with `loom new other <name> --label doc --system <slug> --from page.html` and gate it with `loom check`.
- **More than markdown can say.** When a doc needs a diagram, make the diagram its own artifact (`diagram.md`) and refer to its id.
