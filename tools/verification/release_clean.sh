#!/usr/bin/env bash
# task verify:release-clean (spec 002, T042, FR-015a): no release build contains a seeded defect.
#
# Builds each release binary with the command of its Containerfile (`cargo build --release --locked --bin <name>`).
# Then it fails if a binary contains a mutant name or symbol:
#   - the cfg name `kani_mutant`;
#   - each mutant id of tools/verification/mutants/kani.yaml and mutants/exhaustive.yaml (the value of its
#     `kani_mutant` cfg);
#   - each harness name of tools/verification/kani.yaml (the Kani proofs build only under `cfg(kani)`);
#   - each test name of tools/verification/exhaustive.yaml (the bounded exhaustive tests build only under `cfg(test)`).
# It also fails if RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS sets a mutant cfg: such a build is no release build.
#
# Usage: release_clean.sh [--only <slice>] [<binary>...]
#   No argument: build the release binaries of the slices below, then check them.
#   --only <slice>: build and check only the binary of that slice (the base name of its directory, e.g.
#     credential-broker or cli). Each slice is its own PR part: task verify:ci-release-clean-<slice> (SC-004).
#   With arguments: check the given binaries only (e.g. binaries copied from an image), no build.
# CARGO_TARGET_DIR (optional): the target directory of the builds; default <slice>/target.
# Exit codes: 0 clean, 1 a binary contains a mutant name or symbol, 3 usage or build error.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
tool="$root/tools/verification"

# Slice directory and binary name: the release binaries of the images (Containerfiles) and of the CLI.
builds=(
  "services/control-api control-api"
  "services/agent-runtime worker"
  "services/credential-broker credential-broker"
  "apps/cli cli"
)

only=""
if [ "${1:-}" = "--only" ]; then
  only="${2:-}"
  shift 2 || { echo "release-clean: --only needs a slice name" >&2; exit 3; }
  match=0
  for entry in "${builds[@]}"; do
    read -r dir _ <<<"$entry"
    if [ "$(basename "$dir")" = "$only" ]; then match=1; fi
  done
  if [ "$match" = 0 ]; then
    echo "release-clean: --only $only: no such slice in the builds list" >&2
    exit 3
  fi
fi

if printf '%s\n' "${RUSTFLAGS:-}" "${CARGO_ENCODED_RUSTFLAGS:-}" | grep -q 'kani_mutant'; then
  echo "release-clean: RUSTFLAGS sets a kani_mutant cfg; a release build must not (FR-015a)" >&2
  exit 1
fi

# The names to find: the cfg name, each mutant id, and each harness function name.
mapfile -t names < <(
  python3 - "$tool/mutants/kani.yaml" "$tool/mutants/exhaustive.yaml" "$tool/kani.yaml" "$tool/exhaustive.yaml" <<'EOF'
import re, sys
names = {"kani_mutant"}
for path in sys.argv[1:3]:
    for line in open(path, encoding="utf-8"):
        m = re.match(r"\s*- id:\s*([a-z0-9-]+)\s*$", line)
        if m:
            names.add(m[1])
for line in open(sys.argv[3], encoding="utf-8"):
    m = re.match(r"\s*- name:\s*(\S+)\s*$", line)
    if m:
        names.add(m[1].rsplit("::", 1)[-1])
for line in open(sys.argv[4], encoding="utf-8"):
    m = re.match(r"\s*test:\s*(\S+)\s*$", line)
    if m:
        names.add(m[1].rsplit("::", 1)[-1])
print("\n".join(sorted(names)))
EOF
)
if [ "${#names[@]}" -lt 2 ]; then
  echo "release-clean: no mutant names found in $tool/mutants/kani.yaml" >&2
  exit 3
fi

binaries=("$@")
if [ "${#binaries[@]}" -eq 0 ]; then
  for entry in "${builds[@]}"; do
    read -r dir bin <<<"$entry"
    if [ -n "$only" ] && [ "$(basename "$dir")" != "$only" ]; then continue; fi
    echo "release-clean: cargo build --release --locked --bin $bin ($dir)"
    if ! (cd "$root/$dir" && SQLX_OFFLINE=true cargo build --release --locked --bin "$bin" --quiet); then
      echo "release-clean: release build failed: $dir $bin" >&2
      exit 3
    fi
    binaries+=("${CARGO_TARGET_DIR:-$root/$dir/target}/release/$bin")
  done
fi

found=0
for binary in "${binaries[@]}"; do
  if [ ! -f "$binary" ]; then
    echo "release-clean: not found: $binary" >&2
    exit 3
  fi
  hits=()
  for name in "${names[@]}"; do
    if grep -aqF -- "$name" "$binary"; then
      hits+=("$name")
    fi
  done
  if [ "${#hits[@]}" -gt 0 ]; then
    echo "release-clean: FAIL $binary contains: ${hits[*]}"
    found=1
  else
    echo "release-clean: clean $binary (${#names[@]} names checked)"
  fi
done
exit "$found"
