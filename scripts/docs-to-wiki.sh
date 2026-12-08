#!/usr/bin/env bash
# Render docs/ as GitHub wiki pages into an output folder.
#
# docs/ is the source of truth, reviewed in pull requests. The Wiki workflow
# (.github/workflows/wiki.yml) runs this on every push to main and publishes
# the result, so the wiki is never edited by hand.
#
# Usage: scripts/docs-to-wiki.sh <out-dir>
set -euo pipefail

out="${1:?usage: scripts/docs-to-wiki.sh <out-dir>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
repo="${GITHUB_REPOSITORY:-wreckage0907/loom}"
sha="${GITHUB_SHA:-$(git -C "$root" rev-parse HEAD 2>/dev/null || echo unknown)}"
blob="https://github.com/$repo/blob/main"

# Every docs page, in sidebar order: file|wiki page|what it covers.
pages=(
  "overview.md|How-loom-works|The terminal, browser and agent sides, and install details"
  "commands.md|Commands|Every subcommand and flag"
  "storage.md|Storage|The ~/.loom layout and how a project finds its system"
  "components.md|Components|The recipe manifest, recipe CSS and specimen rules"
  "rules.md|Rules-and-the-gate|YAML Do/Don't rules, enforce kinds and what loom check checks"
  "agent-contract.md|Agent-contract|Exit codes and the JSON error envelope"
  "skills.md|Skills|The agent skill that ships with loom"
  "development.md|Development|Building, the verification layers, the test map and CI"
)

title_of() {
  printf '%s' "${1//-/ }"
}

# A new docs page must be listed above, or it would silently miss the wiki.
for path in "$root"/docs/*.md; do
  file="$(basename "$path")"
  listed=false
  for entry in "${pages[@]}"; do
    [[ "${entry%%|*}" == "$file" ]] && listed=true
  done
  if [[ "$listed" == false ]]; then
    echo "error: docs/$file is not in the page list of scripts/docs-to-wiki.sh" >&2
    exit 1
  fi
done

rm -rf "$out"
mkdir -p "$out"

# Links between docs pages become wiki links; links out of docs/ point at
# the repository on GitHub.
link_rules=(-e "s#\\]\\(\\.\\./([^)]*)\\)#](${blob}/\\1)#g")
for entry in "${pages[@]}"; do
  IFS='|' read -r file page _ <<<"$entry"
  link_rules+=(-e "s#\\]\\(${file//./\\.}(\\#[^)]*)?\\)#](${page}\\1)#g")
done

for entry in "${pages[@]}"; do
  IFS='|' read -r file page _ <<<"$entry"
  # The wiki titles each page from its name, so the leading H1 is dropped.
  awk 'NR == 1 && /^# / { next } { print }' "$root/docs/$file" |
    sed -E "${link_rules[@]}" >"$out/$page.md"
done

if grep -nE '\]\([^):#]+\.md(#[^)]*)?\)' "$out"/*.md; then
  echo "error: the links above point at docs files the wiki does not have" >&2
  exit 1
fi

if [[ -d "$root/docs/images" ]]; then
  cp -R "$root/docs/images" "$out/images"
fi

{
  echo "loom keeps your design systems in one place on your machine, and fails any HTML page that uses a colour or a size the system doesn't have."
  echo
  echo "Start with the [README](${blob}/README.md) for install and a five-minute tour. This wiki is the reference:"
  echo
  echo "| Page | Covers |"
  echo "|---|---|"
  for entry in "${pages[@]}"; do
    IFS='|' read -r _ page covers <<<"$entry"
    echo "| [$(title_of "$page")]($page) | $covers |"
  done
  echo
  echo "Release notes are in the [changelog](${blob}/CHANGELOG.md)."
} >"$out/Home.md"

{
  echo "**[Home](Home)**"
  echo
  for entry in "${pages[@]}"; do
    IFS='|' read -r _ page _ <<<"$entry"
    echo "- [$(title_of "$page")]($page)"
  done
} >"$out/_Sidebar.md"

{
  echo "<sub>Generated from [\`docs/\`](https://github.com/$repo/tree/main/docs) at [\`${sha:0:7}\`](https://github.com/$repo/commit/$sha). Edit it there through a pull request: changes made in the wiki are overwritten.</sub>"
} >"$out/_Footer.md"

echo "rendered ${#pages[@]} pages into $out"
