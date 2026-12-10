# Dependency update spike: Renovate + OSV-Scanner (2026-12-11)

Question: can open-source tools replace Dependabot for update pull requests and vulnerability alerts?
Result: both work. OSV-Scanner now checks the lockfiles in CI (`task vulns`).
Renovate was dropped on 2026-12-11: pull requests that run CI need a GitHub App, and the owner
judged that setup too complex. Decision: ADR-0020 in `knowledge/architecture/decisions/`.

## Method

Both tools ran in Docker on a clone of `main` at commit `f3df5c2`, with no GitHub token.

```bash
docker run --rm -v "$PWD":/src:ro ghcr.io/google/osv-scanner:latest scan source -r /src
docker run --rm -u "$(id -u):$(id -g)" -v "$PWD":/usr/src/app -w /usr/src/app \
  -e RENOVATE_PLATFORM=local -e RENOVATE_DRY_RUN=lookup \
  -e RENOVATE_CONFIG_FILE=/usr/src/app/renovate.json -e HOME=/tmp \
  -e LOG_LEVEL=debug -e LOG_FORMAT=json renovate/renovate:latest renovate
```

With `RENOVATE_PLATFORM=local`, Renovate ignores `renovate.json` in the repository. Pass it with `RENOVATE_CONFIG_FILE`.

## OSV-Scanner 2.7.1

* Scanned 8 lockfiles (5 `Cargo.lock`, 3 `package-lock.json`) in about 7 s. Exit code 1 on a finding.
* Found 6 advisories in 16 package entries:

| Advisory | Package | Severity | Fixed in |
| --- | --- | --- | --- |
| GHSA-5gmw-xhrv-c9v3, GHSA-85c8-ppgw-ccpr | tinypool 1.1.1 (ui, runner, mock-model) | 9.5 | 2.1.2 |
| GHSA-82fw-gwwq-j7x9, GHSA-qxg6-89mg-rqv8 | @vitest/mocker and vitest 3.2.7 (same) | 5.9, 4.7 | 4.1.12 |
| RUSTSEC-2026-0543 | chrono 0.4.45, unmaintained (from the Temporal SDK) | none | none |
| RUSTSEC-2024-0449 | unsafe-libyaml 0.2.11, unmaintained (from serde_yaml) | none | none |

* Dependabot reported the npm advisories only. OSV-Scanner also reads RustSec.
* After vitest 4.1.12 (commit `4ec1739`), only the two unmaintained crates remain. `osv-scanner.toml` ignores them until 2027-03-11.

## Renovate 45.28.5

* Found 240 dependencies: Cargo 106, GitHub Actions 50, npm 40, Dockerfile 21, Kustomize 16, rust-toolchain 5, pip 2.
* Proposed 51 updates: 14 patch, 26 minor, 11 major.
* Without a token, 42 dependencies are skipped (`github-token-required`), mostly GitHub Actions.
* The default config needs these rules (the dropped `renovate.json` had them):
  * Skip the overlay digests (owned by `tools/promote.sh`) and the own images `ghcr.io/scrollout/*` (401 otherwise).
  * Read the ArgoCD Applications: the `argocd` manager needs a file pattern. Then it finds 22 dependencies, e.g. the Temporal and OTel Collector charts.
  * Block major updates of Node (24 is pinned) and PostgreSQL (16 is pinned, ADR-0011).
  * Group by component. With the rules: 13 branches, e.g. `renovate/ui`, `renovate/platform`, `renovate/major-vitest-monorepo`.
* Lookup mode took about 55 s.

## Not tested

* Pull request creation. The built-in `GITHUB_TOKEN` is not enough: its pull requests start no CI,
  and it cannot change workflow files. A GitHub App or a personal token is needed.
* Auto-merge: off by default; not configured.
