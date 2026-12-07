#!/bin/sh
# Install loom and its agent skill from the latest GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/wreckage0907/loom/main/install.sh | sh
#
# Environment:
#   LOOM_VERSION      release tag to install, for example v0.1.1 (default: latest)
#   LOOM_INSTALL_DIR  where the binary goes (default: ~/.local/bin)
#   LOOM_SKILLS_DIR   one skills folder to install into, instead of the defaults
#                     (~/.agents/skills, plus ~/.claude/skills when ~/.claude exists)
set -eu

repo="wreckage0907/loom"
install_dir="${LOOM_INSTALL_DIR:-$HOME/.local/bin}"

say() {
  printf 'loom: %s\n' "$*"
}

fail() {
  printf 'loom: error: %s\n' "$*" >&2
  exit 1
}

need() {
  command -v "$1" >/dev/null 2>&1 || fail "this installer needs \`$1\`"
}

need curl
need tar
need uname

os="$(uname -s)"
arch="$(uname -m)"
case "$os/$arch" in
  Darwin/arm64) target="aarch64-apple-darwin" ;;
  Linux/x86_64 | Linux/amd64) target="x86_64-unknown-linux-gnu" ;;
  *)
    fail "no prebuilt loom for $os/$arch yet. Install with Rust instead: cargo install --locked --git https://github.com/$repo"
    ;;
esac

version="${LOOM_VERSION:-}"
if [ -z "$version" ]; then
  latest="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest")" ||
    fail "could not reach GitHub to find the latest release"
  version="${latest##*/}"
fi
case "$version" in
  v*) ;;
  *) fail "could not work out the latest release (got \`$version\`); set LOOM_VERSION=v0.1.1 and retry" ;;
esac

name="loom-$version-$target"
url="https://github.com/$repo/releases/download/$version/$name.tar.gz"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

say "downloading $name"
curl -fsSL "$url" -o "$tmp/$name.tar.gz" || fail "download failed: $url"
curl -fsSL "$url.sha256" -o "$tmp/$name.tar.gz.sha256" || fail "checksum download failed: $url.sha256"

expected="$(cut -d ' ' -f 1 <"$tmp/$name.tar.gz.sha256")"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$tmp/$name.tar.gz" | cut -d ' ' -f 1)"
elif command -v shasum >/dev/null 2>&1; then
  actual="$(shasum -a 256 "$tmp/$name.tar.gz" | cut -d ' ' -f 1)"
else
  fail "this installer needs \`sha256sum\` or \`shasum\` to verify the download"
fi
[ "$expected" = "$actual" ] || fail "checksum mismatch for $name.tar.gz; nothing was installed"

tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
[ -x "$tmp/$name/loom" ] || fail "the archive has no loom binary"

mkdir -p "$install_dir"
cp "$tmp/$name/loom" "$install_dir/loom.new"
chmod 755 "$install_dir/loom.new"
mv -f "$install_dir/loom.new" "$install_dir/loom"
say "installed $("$install_dir/loom" --version) to $install_dir/loom"

install_skill() {
  dest="$1/loom"
  mkdir -p "$1"
  rm -rf "$dest"
  cp -R "$tmp/$name/skills/loom" "$dest"
  say "installed the agent skill to $dest"
}

if [ -n "${LOOM_SKILLS_DIR:-}" ]; then
  install_skill "$LOOM_SKILLS_DIR"
else
  install_skill "$HOME/.agents/skills"
  if [ -d "$HOME/.claude" ]; then
    install_skill "$HOME/.claude/skills"
  fi
fi

case ":$PATH:" in
  *":$install_dir:"*) ;;
  *)
    say "$install_dir is not on your PATH. Add this to your shell profile:"
    # $PATH stays literal: the user pastes this line into their profile.
    # shellcheck disable=SC2016
    printf '\n  export PATH="%s:$PATH"\n\n' "$install_dir"
    ;;
esac

say "done. Run \`loom doctor\` to check the setup."
