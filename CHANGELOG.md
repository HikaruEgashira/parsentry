# Changelog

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
