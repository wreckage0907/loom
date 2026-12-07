#!/usr/bin/env bash
# Conventional-commit gate. Used as the `commit-msg` hook (argument: the
# message file) and by CI on every commit and the PR title.
#
#   type(scope)!: subject
#
# Types: feat fix docs style refactor perf test build ci chore revert release.
# Scope is optional and lowercase. The header is at most 72 characters, the
# subject does not end with a period, and a body is separated by a blank line.
# Merge and `git revert` headers pass. `fixup!`/`squash!` pass locally and are
# rejected with `--strict`, which CI uses.
set -euo pipefail

strict=0
if [[ ${1:-} == --strict ]]; then
  strict=1
  shift
fi
file=${1:?usage: commit-msg.sh [--strict] <message-file>}

# Drop git's comment lines and the scissors section.
message=$(sed -e '/^# ------------------------ >8 ------------------------$/,$d' -e '/^#/d' "$file")
header=$(printf '%s\n' "$message" | sed -n '1p')
second=$(printf '%s\n' "$message" | sed -n '2p')

fail() {
  printf 'commit-msg: %s\n  header: %s\n' "$1" "$header" >&2
  printf '  expected: type(scope)!: subject, e.g. "feat(tui): add fuzzy search"\n' >&2
  exit 1
}

[[ -n $header ]] || fail "empty message"

case $header in
  "Merge "* | "Revert \""*) exit 0 ;;
  "fixup! "* | "squash! "* | "amend! "*)
    [[ $strict -eq 0 ]] || fail "autosquash commits must be squashed before merge"
    exit 0
    ;;
esac

types='feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert|release'
pattern="^($types)(\\([a-z0-9][a-z0-9-]*\\))?!?: [^ ].*$"

[[ $header =~ $pattern ]] || fail "header is not a conventional commit"
(( ${#header} <= 72 )) || fail "header is ${#header} characters (max 72)"
[[ $header != *. ]] || fail "header ends with a period"
[[ -z $second ]] || fail "second line must be blank"
exit 0
