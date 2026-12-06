<div align="center">

  <img width="250" src="./logo.png" alt="Parsentry Logo">

**Spec-driven threat modeling scanner.**

Give Parsentry anything that describes a system — governance controls, specifications, design docs,
IaC, CI pipelines, API definitions, source code. An AI agent writes the threat model as a **TLA+
specification**, TLC **model-checks every requirement**, and each requirement the design cannot uphold
comes back as a finding with a **counterexample trace**.

</div>

[日本語](README.ja.md)

## Why

Code scanners find bugs in what was built. Governance documents state what must hold. Between them is
the design, where the most expensive risks live: a hotfix path that skips the checks, a drift
remediation that silently overwrites evidence, a trust policy that one missing guard turns into a
credential leak. Parsentry makes the design executable, so those risks become reproducible traces
instead of review comments.

```
inputs ──▶ ingest ──▶ model ──────────▶ check ──────────▶ conformance ──────▶ report
(any)     classify   agent writes      TLC explores       agent checks the    SARIF · Gemara
                     requirements,     every state;       implementation      EvaluationLog ·
                     threats, TLA+,    violations =       provides the        Markdown
                     traceability      design risks       spec's guards
```

## Inputs

Mix any of these in one scan; each file is classified by name and content.

| Kind | Examples |
|---|---|
| controls | Gemara / OSCAL catalogs, CUE, control descriptions (統制記述書) |
| specification | Markdown, RST, AsciiDoc, **docx / pptx / xlsx**, PDF (via `pdftotext`) |
| formal-spec | TLA+ modules and configs, Alloy, Quint, P |
| infrastructure | Terraform, CloudFormation, Kubernetes, Dockerfile, Nix |
| pipeline | GitHub Actions, GitLab CI, Buildkite |
| interface | OpenAPI, AsyncAPI, GraphQL, protobuf |
| source / manifest | 20+ languages, package manifests and lockfiles |

Inputs can be local paths, `owner/repo`, or https git URLs.

## Findings

| Rule | Meaning |
|---|---|
| `spec/property-violated` | The design admits a behaviour that breaks a property a requirement relies on. Carries the TLC counterexample. |
| `spec/vacuous-property` | A sanity model (`expect: violation`) found no violation — the guarded property may hold vacuously. |
| `spec/model-error` | The specification could not be checked (after up to 3 agent repair rounds). |
| `trace/property-not-checked` | A traced property is not in any passing model's INVARIANT / PROPERTY. |
| `trace/requirement-without-property` | A requirement has no behavioural property (reason recorded; needs other evidence). |
| `model/threat-without-property` | A high/critical threat has no property in the specification. |
| `impl/nonconformance` | The implementation does not provide a guard the specification assumes. |

Each requirement is evaluated as **Passed**, **Failed**, **Needs Review** or **Not Run** and written to a
Gemara-shaped `evaluation-log.yaml`.

## Usage

### As an agent skill (Claude Code, Codex, …)

```bash
npx skills add HikaruEgashira/parsentry
```

Ask the agent to "scan these controls and this repo with parsentry". The agent runs
`parsentry scan <inputs…>`, follows the printed prompt, and re-runs the command until it prints
`PARSENTRY_SCAN_COMPLETE`.

### Unattended

```bash
parsentry setup                       # download + verify the pinned tla2tools.jar (needs Java 11+)
parsentry scan --agent "claude -p --permission-mode acceptEdits" \
  docs/controls.md ./infra owner/service
```

`--agent` is any command that reads a prompt on stdin. Conformance reviews run as parallel agent
processes (`--jobs`). `--fail-on-error` exits 1 on a Failed evaluation for CI gates.

Outputs land in the work directory (`parsentry workdir <inputs…>`): `report.md`, `findings.sarif.json`,
`evaluation-log.yaml`, `findings.json`, `evaluation.json`, `model/threat-model.json`, `model/spec/*.tla`.

State is content-addressed: re-running with unchanged inputs costs nothing; changed inputs rebuild the
model starting from the previous one and the report lists new / resolved findings.

### Web UI

```bash
cargo build --release && cd web
PARSENTRY_BIN=../target/release/parsentry \
PARSENTRY_AGENT="claude -p --permission-mode acceptEdits" \
bun src/server.ts                      # http://127.0.0.1:8765
```

Submit repositories or upload documents and folders, watch phases and TLC runs live, and read
requirements, findings, counterexample traces (one column per state, changed values highlighted),
the threat model and the specification.

| Variable | Default | |
|---|---|---|
| `PARSENTRY_HOST` / `PARSENTRY_PORT` | `127.0.0.1` / `8765` | A non-loopback host requires a token. |
| `PARSENTRY_API_TOKEN` | — | Bearer token for every `/api/` request. |
| `PARSENTRY_AGENT` | — | Agent command; server configuration only, never taken from requests. |
| `PARSENTRY_INPUT_ROOTS` | — | `:`-separated local directories scans may read. Otherwise only uploads and remote repositories. |
| `PARSENTRY_DATA` | `./data` | SQLite registry, uploads, scan work directories. |
| `PARSENTRY_MAX_SCANS` | `2` | Concurrent scans. |

```bash
docker run -p 8765:8765 -e PARSENTRY_API_TOKEN=… -e PARSENTRY_AGENT=… ghcr.io/hikaruegashira/parsentry
```

## Example

[`examples/release-pipeline`](examples/release-pipeline) has four controls, a design doc and a deploy
workflow. The design's hotfix path lets a maintainer deploy without checks, and the workflow's
`if: always()` deploys even when checks fail. A real run with Claude Code reported:

```
[error] DeployRequiresPassingChecks does not hold in the design (spec/Pipeline.cfg)
  TLC found a 6-step behaviour of spec/Pipeline.tla that violates DeployRequiresPassingChecks.
  The design therefore cannot satisfy: RP-01.02 …
  Steps: Initial predicate → PRChecks → PRChecks → Merge → AssumeRole → Hotfix.
[error] Deploy runs even when checks fail (if: always())   ci/deploy.yml:18
```

## Install

```bash
cargo install parsentry        # or: mise use -g github:HikaruEgashira/parsentry
```

## License

AGPL-3.0
