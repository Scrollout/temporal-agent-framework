#!/usr/bin/env bash
# task verify:setup (T003, FR-016): fetch each pinned verification tool once, check its SHA-256,
# and install it into a cache outside the checkout. After setup, the checks run offline.
# Pins: the `env` block of .github/workflows/ci.yml (single source; T001).
# Cache: $VERIFY_CACHE, default ${XDG_CACHE_HOME:-$HOME/.cache}/temporal-verify.
# Tools: VERIFY_TOOLS (space separated), default "python jdk quint apalache cargo-mutants kani".
#
# Usage: setup.sh [install|check|env]
#   install  Download, check the SHA-256, install. Reuses a cached archive if its checksum matches.
#   check    No network. Exit 3 if a tool is missing or differs from its pin.
#   env      Print the environment for the checks (PATH, QUINT_HOME), e.g. eval "$(setup.sh env)".
# Exit codes: 0 ok; 3 checksum mismatch, missing tool, different version, or unsupported platform.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
ci_yml="${VERIFY_CI_YML:-$root/.github/workflows/ci.yml}"
cache="${VERIFY_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/temporal-verify}"
tools="${VERIFY_TOOLS:-python jdk quint apalache cargo-mutants kani}"
mode="${1:-install}"

die() { echo "verify:setup: $*" >&2; exit 3; }

# pin <NAME>: the value of NAME in the env block of ci.yml (a line `  NAME: value  # comment`).
pin() {
  local v
  v="$(sed -n -E "s/^  $1:[[:space:]]*([^[:space:]#]+).*/\1/p" "$ci_yml" | head -n 1)"
  [ -n "$v" ] || die "no pin $1 in $ci_yml"
  printf '%s' "$v"
}

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ;;
  *) [ "$mode" = env ] || die "unsupported platform $(uname -s)-$(uname -m); the pins are for Linux x86_64" ;;
esac

QUINT_VERSION="$(pin QUINT_VERSION)"
QUINT_EVALUATOR_VERSION="$(pin QUINT_EVALUATOR_VERSION)"
APALACHE_VERSION="$(pin APALACHE_VERSION)"
JDK_VERSION="$(pin JDK_VERSION)"
KANI_VERSION="$(pin KANI_VERSION)"
CARGO_MUTANTS_VERSION="$(pin CARGO_MUTANTS_VERSION)"

bin="$cache/bin"
quint_home="$cache/quint-home"
jdk_dir="$cache/jdk-$JDK_VERSION"
kani_root="$cache/kani-$KANI_VERSION"
venv="$cache/venv"
stamp="$cache/versions"   # one line per installed tool: `<tool> <version>`

print_env() {
  echo "export PATH=\"$bin:$venv/bin:\$PATH\""
  echo "export QUINT_HOME=\"$quint_home\""
  echo "export JAVA_HOME=\"$jdk_dir\""
  echo "export KANI_HOME=\"$cache/kani-home\""
}

want_version() { # want_version <tool>: the pinned version of a tool
  case "$1" in
    python) sha256sum "$here/requirements.txt" | cut -c1-16 ;;
    jdk) echo "$JDK_VERSION" ;;
    quint) echo "$QUINT_VERSION evaluator=$QUINT_EVALUATOR_VERSION" ;;
    apalache) echo "$APALACHE_VERSION" ;;
    cargo-mutants) echo "$CARGO_MUTANTS_VERSION" ;;
    kani) echo "$KANI_VERSION" ;;
    *) die "unknown tool $1 (VERIFY_TOOLS)" ;;
  esac
}

installed_version() { # installed_version <tool>: from the stamp file, empty if not installed
  [ -f "$stamp" ] || return 0
  sed -n -E "s/^$1 (.*)$/\1/p" "$stamp" | tail -n 1
}

record() { # record <tool>: write the pinned version of a tool into the stamp file
  local tmp
  tmp="$(mktemp)"
  { [ -f "$stamp" ] && grep -v -E "^$1 " "$stamp" || true; echo "$1 $(want_version "$1")"; } >"$tmp"
  mv "$tmp" "$stamp"
}

check() {
  local t fail=0 got want
  for t in $tools; do
    want="$(want_version "$t")"
    got="$(installed_version "$t")"
    if [ "$got" != "$want" ]; then
      echo "verify:setup: $t: installed '${got:-none}', pinned '$want'. Run: task verify:setup" >&2
      fail=1
    fi
  done
  [ "$fail" -eq 0 ] || exit 3
  echo "verify:setup: all tools match their pins ($tools)"
}

# fetch <name> <url> <sha256>: download into the cache once, check the SHA-256, print the path.
fetch() {
  local name="$1" url="$2" sum="$3" file="$cache/downloads/$1"
  mkdir -p "$cache/downloads"
  if [ -f "$file" ] && echo "$sum  $file" | sha256sum -c --status -; then
    echo "$file"; return
  fi
  echo "verify:setup: download $url" >&2
  curl -fsSL --retry 3 -o "$file.part" "$url" || die "download failed: $url"
  if ! echo "$sum  $file.part" | sha256sum -c --status -; then
    rm -f "$file.part"
    die "SHA-256 mismatch for $name (pin in $ci_yml)"
  fi
  mv "$file.part" "$file"
  echo "$file"
}

link() { mkdir -p "$bin"; ln -sfn "$1" "$bin/$2"; }

install_python() {
  [ -x "$venv/bin/python" ] || python3 -m venv "$venv" || die "python3 -m venv failed (install python3-venv)"
  "$venv/bin/python" -m pip install --quiet --disable-pip-version-check -r "$here/requirements.txt"
}

install_jdk() {
  local file asset major
  major="${JDK_VERSION%%.*}"
  asset="OpenJDK${major}U-jdk_x64_linux_hotspot_${JDK_VERSION//+/_}.tar.gz"
  file="$(fetch "$asset" \
    "https://github.com/adoptium/temurin${major}-binaries/releases/download/jdk-${JDK_VERSION//+/%2B}/$asset" \
    "$(pin JDK_SHA256)")"
  rm -rf "$jdk_dir" && mkdir -p "$jdk_dir"
  tar -xzf "$file" -C "$jdk_dir" --strip-components=1
  link "$jdk_dir/bin/java" java
}

install_quint() {
  local file evaluator asset
  file="$(fetch "quint-$QUINT_VERSION-linux-amd64" \
    "https://github.com/informalsystems/quint/releases/download/v$QUINT_VERSION/quint-linux-amd64" \
    "$(pin QUINT_SHA256)")"
  mkdir -p "$cache/quint-$QUINT_VERSION"
  install -m 0755 "$file" "$cache/quint-$QUINT_VERSION/quint"
  link "$cache/quint-$QUINT_VERSION/quint" quint
  # Quint fetches its Rust evaluator on first use. Install the pinned one, so the checks run offline.
  asset="quint_evaluator-x86_64-unknown-linux-gnu.tar.gz"
  evaluator="$(fetch "quint_evaluator-$QUINT_EVALUATOR_VERSION-$asset" \
    "https://github.com/informalsystems/quint/releases/download/evaluator/v$QUINT_EVALUATOR_VERSION/$asset" \
    "$(pin QUINT_EVALUATOR_SHA256)")"
  mkdir -p "$quint_home/rust-evaluator-v$QUINT_EVALUATOR_VERSION"
  tar -xzf "$evaluator" -C "$quint_home/rust-evaluator-v$QUINT_EVALUATOR_VERSION"
  chmod +x "$quint_home/rust-evaluator-v$QUINT_EVALUATOR_VERSION/quint_evaluator"
  local got
  got="$("$bin/quint" --version)"
  [ "$got" = "$QUINT_VERSION" ] || die "quint --version is '$got', pinned '$QUINT_VERSION'"
}

install_apalache() {
  local file dist="$quint_home/apalache-dist-$APALACHE_VERSION"
  # Quint looks for $QUINT_HOME/apalache-dist-<version>/apalache (its own download layout).
  file="$(fetch "apalache-$APALACHE_VERSION.tgz" \
    "https://github.com/apalache-mc/apalache/releases/download/v$APALACHE_VERSION/apalache.tgz" \
    "$(pin APALACHE_SHA256)")"
  rm -rf "$dist" && mkdir -p "$dist"
  tar -xzf "$file" -C "$dist"
  [ -f "$dist/apalache/lib/apalache.jar" ] || die "apalache.jar missing after unpack"
}

install_cargo_mutants() {
  local file dir="$cache/cargo-mutants-$CARGO_MUTANTS_VERSION"
  file="$(fetch "cargo-mutants-$CARGO_MUTANTS_VERSION-x86_64-unknown-linux-gnu.tar.gz" \
    "https://github.com/sourcefrog/cargo-mutants/releases/download/v$CARGO_MUTANTS_VERSION/cargo-mutants-x86_64-unknown-linux-gnu.tar.gz" \
    "$(pin CARGO_MUTANTS_SHA256)")"
  rm -rf "$dir" && mkdir -p "$dir"
  tar -xzf "$file" -C "$dir"
  local exe
  exe="$(find "$dir" -type f -name cargo-mutants | head -n 1)"
  [ -n "$exe" ] || die "cargo-mutants binary missing after unpack"
  link "$exe" cargo-mutants
}

install_kani() {
  local file
  command -v cargo >/dev/null || die "cargo not found (export PATH=\$HOME/.cargo/bin:\$PATH)"
  file="$(fetch "kani-$KANI_VERSION-x86_64-unknown-linux-gnu.tar.gz" \
    "https://github.com/model-checking/kani/releases/download/kani-$KANI_VERSION/kani-$KANI_VERSION-x86_64-unknown-linux-gnu.tar.gz" \
    "$(pin KANI_SHA256)")"
  # The kani-verifier crate comes from crates.io; Cargo checks its registry checksum.
  cargo install --quiet --locked --root "$kani_root" kani-verifier --version "$KANI_VERSION"
  # KANI_HOME keeps the bundle in the cache, not in ~/.kani. It holds one kani-<version> directory per version.
  KANI_HOME="$cache/kani-home" "$kani_root/bin/cargo-kani" setup --use-local-bundle "$file"
  link "$kani_root/bin/cargo-kani" cargo-kani
  link "$kani_root/bin/kani" kani
}

case "$mode" in
  env) print_env; exit 0 ;;
  check) check; exit 0 ;;
  install) ;;
  *) echo "usage: $0 [install|check|env]" >&2; exit 3 ;;
esac

command -v curl >/dev/null || die "curl not found"
mkdir -p "$cache"
for t in $tools; do
  want_version "$t" >/dev/null
  if [ "$(installed_version "$t")" = "$(want_version "$t")" ]; then
    echo "verify:setup: $t $(want_version "$t") (cached)"
    continue
  fi
  echo "verify:setup: install $t $(want_version "$t")"
  "install_${t//-/_}"
  record "$t"
done
echo "verify:setup: done. Cache: $cache"
