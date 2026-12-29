# Changelog

## [4.8.3] - 2026-12-29

- Codex runs on macOS when neither `CODEX_CA_CERTIFICATE` nor `SSL_CERT_FILE` is set: the worker passes `/etc/ssl/cert.pem`. Inside the sandbox Codex cannot load the system's certificates, and every run failed with "workspace routing discovery failed".
- A run records the model its command asks for (`-m`, `--model`) when the harness does not report one, as Codex does not.

## [4.8.2] - 2026-12-24

- Scans that run at the same time no longer report a broken spec at random: every TLC run gets its own Java temp directory. TLC unpacks its standard modules there under fixed names, so concurrent runs overwrote and deleted each other's files.
- The agent sandbox keeps settings, hooks and instruction files read-only in `CLAUDE_CONFIG_DIR` and `CODEX_HOME` too. Before, only the files in `~/.claude` and `~/.codex` were protected.
- `scripts/install-launchd.sh` installs a copy of the worker and the screen in `$PARSENTRY_HOME/app`, so the services keep running when the checkout is deleted.
- A release publishes to crates.io only after every target has built.

## [4.8.1] - 2026-12-22

- `newest_holding` takes the artifacts newest first by their creation time: GitHub lists a repository's artifacts by id, which can put an older run's evidence first.

## [4.8.0] - 2026-12-22

- A `run` check's `evidence` can set `"newest_holding": true` to read the newest run of the workflow (on the branch) that holds the evidence artifact, for a workflow that makes it only when it acts, such as an apply that runs only for a change. The latest run must still have succeeded.
- System models with intent, each traced property mutation-tested on its own; inventory derives perspectives from the system; a standalone evidence collector (#602, #605–#612).

## [4.7.1] - 2026-12-13

- Fixed models can re-evaluate fresh local JSON observations with `snapshot` checks. Missing or stale evidence requires review; contradictory evidence fails. CI result overrides cannot replace observations.

## [4.7.0] - 2026-12-13

### Features
- Agent-generated models now compare documented controls with supplied evidence and normal operations. Existing agent caches are invalidated. Inconclusive conformance reviews require review rather than passing silently.
- The web UI starts on demand and supports explicitly allowed front-end hosts via `PARSENTRY_ALLOWED_HOSTS`.

## [4.6.1] - 2026-12-07

### 🐛 Fixes
- Known violations (report and `results --json`) name the model config, so two models violating the same
  property are told apart.

## [4.6.0] - 2026-12-07

### ✨ Features
- Known violations: a hand-written model's spec may mark violations as `known` (a reference, or
  `{"ref", "until"}`, for the whole spec or per property). They stay `spec/property-violated` errors and
  Failed requirements (also in the EvaluationLog, with the reference), but `--fail-on-error` exits 0 when
  every error is known and unexpired. Past `until` (UTC) they gate again and say they expired.
- The report and `results --json` (`known`) list every known violation each run; findings carry `known`,
  `known_until` and `known_expired`.
- `model/known-resolved` (warning) when a marked property holds again, so the mark is removed.

## [4.5.1] - 2026-12-07

### 🐛 Fixes
- `run` check `evidence.field` indexes arrays (`failing.0.result`).

## [4.5.0] - 2026-12-07

### ✨ Features
- `run` checks: optional `evidence` (`artifact`, `file`, `field`, `pass`) — a JSON field in a run's
  artifact must hold a passing value, else the check fails even when the run succeeded.
- `run` checks: `max_age` is optional; without it the latest completed run is judged at any age.
- `run` checks: artifact names match by prefix (`evidence-` finds `evidence-<run_id>-<attempt>`).
- `run` checks: `"if_no_token": "skip"` makes the check Not Run, with the reason, when no `GH_TOKEN` /
  `GITHUB_TOKEN` is set.
- The same check (same id and definition) may back several requirements; it runs once.
- Findings across scans: the web `/findings` page and `parsentry results --all --json` list every scan's
  findings once each, with the scans they appeared in and each requirement's latest result and history.

## [4.4.0] - 2026-12-07

### 💥 Breaking Changes
- Every agent run is sandboxed by sandbox-runtime (`srt`); there is no unsandboxed mode. Network requests and
  denied file accesses are recorded and shown on the Harness page.

### ✨ Features
- Releases carry `SHA256SUMS` for the single binaries; the guide shows a pinned CI install of parsentry and
  CUE v0.17.1.
- Honeytokens: an agent run that reads one is stopped on the spot.
- Web: bandwidth chart on the dashboard; discovery uses the records table.

### 🐛 Fixes
- Discovery no longer keeps stale GitHub drafts for repositories with a local clone.
- Harness warns when a `harness.yaml` profile cannot work inside `srt`.

## [4.3.0] - 2026-12-07

Continuous evaluation of hand-written controls: a Gemara catalog and TLA+ model you wrote, evaluated
deterministically in CI.

### 💥 Breaking Changes
- `parsentry results --json` prints one object (`scan`, `result`, `requirements`, `failing`, `baseline`,
  `changes`, `findings`) instead of the findings array. The findings are under `findings`.
- `evaluation-log.yaml` follows the Gemara v1.6.0 schema: `frameworks` moved out (see `frameworks.json`),
  `target` and `metadata.mapping-references` added, `steps` record what ran.

### 🎉 New Features
- `scan --model <dir>`: a hand-written threat model is the fixed input — validated and model-checked,
  never written or repaired by an agent (#546). Requirements take `ja.text`.
- Deterministic checks on a requirement's traceability — `script`, `tftest` (with `--check-results`),
  `run` (a workflow run within `max_age`), `external` — in a new `verify` phase; a failed check is an
  `impl/check-failed` error (#547). Hand-written models only.
- `scan --no-agent`: headless runs that decide every requirement from TLC and the deterministic checks;
  `results --json --baseline` reports what changed (#548).
- Input ControlCatalogs and the EvaluationLog are validated with the bundled Gemara v1.6.0 CUE
  (`cue vet`); requirements keep their catalog's `reference-id`, control and applicability (#549).
- `examples/change-control`: a hand-written catalog and model.

## [4.0.0] - 2026-12-06

### 💥 Breaking Changes
- Rewritten from scratch as a spec-driven threat modeling scanner. The v0.x attack-surface orchestrator
  (`merge`, `verify`, `report`, `log`, `serve`, PDF output, issue-tracker sync) is removed.
- Inputs are any mix of paths, `owner/repo` and git URLs; documents, controls catalogs, IaC, pipelines,
  API definitions and source are classified and ingested together.

### 🎉 New Features
- Threat model as TLA+: the agent writes requirements, threats, specs and traceability; TLC model-checks
  every requirement. Violations come back as findings with counterexample traces.
- Sanity models (`expect: violation`) detect vacuous properties; traceability gaps are reported.
- Conformance reviews check that the implementation provides the guards the spec assumes, as parallel
  agent processes (`--agent`, `--jobs`).
- Outputs: SARIF 2.1.0 (with code flows), a Gemara-shaped EvaluationLog, Markdown, JSON.
- Web UI on Bun: submit repositories or uploads, live progress over SSE, counterexample viewer.
- Pinned, checksum-verified `tla2tools.jar` (`parsentry setup`).
