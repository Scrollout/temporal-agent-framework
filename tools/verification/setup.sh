#!/usr/bin/env bash
# task verify:setup (T003, FR-016): fetch each pinned verification tool once, check its SHA-256,
# and install it into a cache outside the checkout. After setup, the checks run offline.
# Pins: the `env` block of .github/workflows/ci.yml (single source; T001).
# Cache: $VERIFY_CACHE, default ${XDG_CACHE_HOME:-$HOME/.cache}/temporal-verify.
# Tools: VERIFY_TOOLS (space separated), default "python jdk quint apalache cargo-mutants kani temporal postgres crates".
#   temporal  the Temporal CLI dev server of the agent-runtime conformance test (T082).
#   postgres  the PostgreSQL image of tools/with-postgres.sh, pulled by its digest and tagged
#             postgres:<tag of deploy/environments/base/kustomization.yaml> (T082). Needs docker.
#   crates    the Rust crates of each slice (`cargo fetch --locked`, T100; research.md R8). The checks then run with
#             CARGO_NET_OFFLINE=true (Taskfile.yml). Version: a hash of the slice lockfiles, so a changed Cargo.lock
#             needs setup again. `check` runs `cargo fetch --locked --offline` per slice (no network).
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
# The PostgreSQL version pin (ADR-0011), as tools/with-postgres.sh reads it.
pg_pin_file="${VERIFY_POSTGRES_PIN_FILE:-$root/deploy/environments/base/kustomization.yaml}"
cache="${VERIFY_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/temporal-verify}"
tools="${VERIFY_TOOLS:-python jdk quint apalache cargo-mutants kani temporal postgres crates}"
# The Rust slices that the checks build (kani.yaml, exhaustive.yaml, conformance, code mutants, release-clean).
crate_slices=(services/control-api services/agent-runtime services/credential-broker apps/cli libs/telemetry)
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

# needs <tool>: read the pins of a tool only if VERIFY_TOOLS has it (`env` reads all).
needs() { [ "$mode" = env ] && return 0; case " $tools " in *" $1 "*) return 0;; *) return 1;; esac; }
QUINT_VERSION="$(needs quint && pin QUINT_VERSION || true)"
QUINT_EVALUATOR_VERSION="$(needs quint && pin QUINT_EVALUATOR_VERSION || true)"
APALACHE_VERSION="$(needs apalache && pin APALACHE_VERSION || true)"
JDK_VERSION="$(needs jdk && pin JDK_VERSION || true)"
KANI_VERSION="$(needs kani && pin KANI_VERSION || true)"
CARGO_MUTANTS_VERSION="$(needs cargo-mutants && pin CARGO_MUTANTS_VERSION || true)"
TEMPORAL_CLI_VERSION="$(needs temporal && pin TEMPORAL_CLI_VERSION || true)"
POSTGRES_DIGEST="$(needs postgres && pin POSTGRES_DIGEST || true)"
POSTGRES_TAG=""
if needs postgres; then
  POSTGRES_TAG="$(awk '/- name: postgres$/{f=1;next} f&&/newTag:/{gsub(/"/,"",$2);print $2;exit}' "$pg_pin_file")"
  [ -n "$POSTGRES_TAG" ] || die "no PostgreSQL pin in $pg_pin_file"
fi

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
    temporal) echo "$TEMPORAL_CLI_VERSION" ;;
    postgres) echo "$POSTGRES_TAG@$POSTGRES_DIGEST" ;;
    crates) (cd "$root" && sha256sum "${crate_slices[@]/%//Cargo.lock}") | sha256sum | cut -c1-16 ;;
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

# present <tool>: true if the installed files are still there. The stamp file cannot see a removed image.
present() {
  case "$1" in
    temporal) [ -x "$bin/temporal" ] ;;
    postgres) pg_has_digest ;;
    crates) crates_cached ;;
    *) return 0 ;;
  esac
}

# crates_cached: each crate of each slice lockfile is in the cargo cache (no network).
crates_cached() {
  local s
  command -v cargo >/dev/null || return 1
  for s in "${crate_slices[@]}"; do
    (cd "$root/$s" && CARGO_NET_OFFLINE=true cargo fetch --locked --offline --quiet) >/dev/null 2>&1 || return 1
  done
}

# pg_has_digest: the local image postgres:<tag> is the pinned digest.
pg_has_digest() {
  local digests
  digests="$(docker image inspect --format '{{json .RepoDigests}}' "postgres:$POSTGRES_TAG" 2>/dev/null)" || return 1
  [[ "$digests" == *"postgres@$POSTGRES_DIGEST"* ]]
}

check() {
  local t fail=0 got want
  for t in $tools; do
    want="$(want_version "$t")"
    got="$(installed_version "$t")"
    if [ "$got" != "$want" ]; then
      echo "verify:setup: $t: installed '${got:-none}', pinned '$want'. Run: task verify:setup" >&2
      fail=1
    elif ! present "$t"; then
      case "$t" in
        postgres) echo "verify:setup: postgres: no image postgres:$POSTGRES_TAG with digest $POSTGRES_DIGEST. Run: task verify:setup" >&2 ;;
        crates) echo "verify:setup: crates: a crate of a slice lockfile is not in the cargo cache (offline fetch failed). Run: task verify:setup" >&2 ;;
        *) echo "verify:setup: $t: missing from the cache. Run: task verify:setup" >&2 ;;
      esac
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

# The Temporal CLI dev server (T082). Version: the one that the pinned temporalio-sdk downloads by default.
install_temporal() {
  local file dir="$cache/temporal-$TEMPORAL_CLI_VERSION" got
  file="$(fetch "temporal_cli_${TEMPORAL_CLI_VERSION}_linux_amd64.tar.gz" \
    "https://github.com/temporalio/cli/releases/download/v$TEMPORAL_CLI_VERSION/temporal_cli_${TEMPORAL_CLI_VERSION}_linux_amd64.tar.gz" \
    "$(pin TEMPORAL_CLI_SHA256)")"
  rm -rf "$dir" && mkdir -p "$dir"
  tar -xzf "$file" -C "$dir" temporal
  got="$("$dir/temporal" --version)"
  [[ "$got" == "temporal version $TEMPORAL_CLI_VERSION "* ]] || die "temporal --version is '$got', pinned '$TEMPORAL_CLI_VERSION'"
  link "$dir/temporal" temporal
}

# The PostgreSQL image (T082): pull by digest (docker checks it), check its version, tag it as with-postgres.sh runs it.
install_postgres() {
  local env_lines version
  command -v docker >/dev/null || die "docker not found (the PostgreSQL image of the conformance tests)"
  docker pull "postgres@$POSTGRES_DIGEST" >/dev/null || die "docker pull postgres@$POSTGRES_DIGEST failed"
  env_lines="$(docker image inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "postgres@$POSTGRES_DIGEST")"
  version="$(sed -n -E 's/^PG_VERSION=//p' <<<"$env_lines")"
  case "$version" in
    "$POSTGRES_TAG" | "$POSTGRES_TAG"-*) ;;
    *) die "postgres@$POSTGRES_DIGEST is PostgreSQL '$version', not PostgreSQL $POSTGRES_TAG ($pg_pin_file). Update POSTGRES_DIGEST in $ci_yml" ;;
  esac
  docker tag "postgres@$POSTGRES_DIGEST" "postgres:$POSTGRES_TAG"
}

# The Rust crates of each slice (T100, FR-016): fetched once, so the checks build offline.
install_crates() {
  local s
  command -v cargo >/dev/null || die "cargo not found (export PATH=\$HOME/.cargo/bin:\$PATH)"
  for s in "${crate_slices[@]}"; do
    echo "verify:setup: cargo fetch --locked ($s)" >&2
    (cd "$root/$s" && CARGO_NET_OFFLINE=false cargo fetch --locked) || die "cargo fetch --locked failed in $s"
  done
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
  if [ "$(installed_version "$t")" = "$(want_version "$t")" ] && present "$t"; then
    echo "verify:setup: $t $(want_version "$t") (cached)"
    continue
  fi
  echo "verify:setup: install $t $(want_version "$t")"
  "install_${t//-/_}"
  record "$t"
done
echo "verify:setup: done. Cache: $cache"
