# Changelog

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
