# Parsentry guide

How parsentry works, its inputs, outputs, harness configuration and the local screen.

## Why

Code scanners find bugs in what was built. Governance documents state what must hold. Between them is
the design, where the most expensive risks live: a hotfix path that skips the checks, a drift
remediation that silently overwrites evidence, a trust policy that one missing guard turns into a
credential leak. Parsentry makes the design executable, so those risks become reproducible traces
instead of review comments.

```
discover ─▶ drafts ─▶ (a person starts the scan)

inputs ─▶ ingest ─▶ inventory ─▶ model ─────────▶ check ────────▶ conformance ─────▶ report
(any +    classify  services,    requirements,    TLC explores    implementation     SARIF · Gemara
framework:)         endpoints,   threats, TLA+    every state;    provides guards;   EvaluationLog ·
                    tables, PII  (design + code), violations =    assets comply      frameworks ·
                                 applies_to,      risks with      per requirement    assets · Markdown
                                 mappings         counterexamples

triage (confirm / false positive) ─▶ lessons in every later scan's prompts
```

Frameworks are inputs: `framework:SOC2`, `framework:ISO42001`, `framework:FedRAMP`, `framework:SLSA`,
`framework:SCS`, `framework:NIST-800-207`, `framework:METI-SMS`, `framework:all`, or a catalog YAML
file (`id`, `title`, `version`, `url`, `criteria: [{id, title}]`). `parsentry frameworks` lists them.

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

Ask the agent to "scan these controls and this repo with parsentry". [SKILL.md](../SKILL.md) tells it how to
operate: run `parsentry scan <inputs…>`, follow each printed prompt (conformance reviews as parallel
subagents), and re-run until `PARSENTRY_SCAN_COMPLETE`.

### With your local harness

Parsentry runs on your machine and drives the agent harnesses you already use — no API keys of its own.

```bash
parsentry setup                       # download + verify the pinned tla2tools.jar (needs Java 11+)
parsentry harness                     # profiles in use: claude / codex on PATH, or ~/…/parsentry/harness.yaml
parsentry scan --harness docs/controls.md ./infra owner/service
parsentry scans                       # recorded scans, newest first
parsentry results latest --level error  # evaluation and findings (--json, --rule, --lang ja)
parsentry broadcast --scan <id> --kind intent "…"   # agents: post a judgement to the live broadcast
parsentry path add --scan <id> --id x --kind fact --label "…"   # agents: grow the exploration path
parsentry report <workdir> --pdf      # audit report in English and Japanese (HTML + PDF)
```

Profiles are tried in priority order with a per-profile concurrency limit. A run that fails before its
first tool call fails over to the next profile; auth and quota failures trip the profile for 1m → 5m →
30m. Every run is recorded with model, tokens, cost and latency, and its transcript (text, thinking,
tool calls and results) is kept. `--agent CMD` runs an ad-hoc harness; `--fail-on-error` exits 1 on a
Failed evaluation for CI gates.

```yaml
# $PARSENTRY_HOME/harness.yaml
language: ja          # en | ja — agent-written text and reports (a scan's --lang overrides it)
profiles:
  - name: claude
    command: claude -p --output-format stream-json --verbose --permission-mode acceptEdits
    priority: 0
    max_concurrent: 4
  - name: codex
    command: codex exec --json --full-auto -
    priority: 1
    max_concurrent: 2
```

State lives in `$PARSENTRY_HOME` (macOS `~/Library/Application Support/parsentry`, Linux
`~/.local/share/parsentry`): one SQLite database (scans, tasks, runs, activity, profile health) and a
work directory per scan with `report.md`, `findings.sarif.json`, `evaluation-log.yaml`,
`model/threat-model.json` and `model/spec/*.tla`. Re-running with unchanged inputs costs nothing;
changed inputs rebuild the model from the previous one and the report lists new / resolved findings.

### Web UI

The local screen for the same state, loopback only.

```bash
cd web && PARSENTRY_BIN=$(which parsentry) bun src/server.ts     # http://127.0.0.1:8766
```

Keep it running on macOS (launchd, restarted on exit and at login):

```bash
scripts/install-launchd.sh             # builds the worker, loads dev.parsentry.web
scripts/install-launchd.sh uninstall
```

- **Dashboard** — scans, evaluations, tokens and cost; start a scan from paths, repositories, or uploaded files and folders.
- **Scan** — requirements, findings with counterexample traces (one column per state, changed values
  highlighted), live agent sessions (tool calls paired with results, thinking, per-run usage), threat
  model, TLA+ spec and TLC runs, outputs.
- **Records** — every harness run. **Harness** — profiles, health, usage by profile and model.

## Example

[`examples/release-pipeline`](../examples/release-pipeline) has four controls, a design doc and a deploy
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
