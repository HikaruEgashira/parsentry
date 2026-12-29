# Parsentry guide

How parsentry works, its inputs, outputs, harness configuration and the local screen.
For the internal structure, including the agent sandbox, see [Architecture](architecture.md).

## Why

Code scanners find bugs in what was built. Governance documents state what must hold. Between them is
the design, where the most expensive risks live: a hotfix path that skips the checks, a drift
remediation that silently overwrites evidence, a trust policy that one missing guard turns into a
credential leak. Parsentry makes the design executable, so those risks become reproducible traces
instead of review comments.

```
scopes ─▶ discover (passive) ─▶ candidates ─▶ (a person picks and starts the scan: active)
  ▲  scopes.yaml: path · owner/repo · org · URL · host · keyword
  └─ new or changed scopes at once, every scope after `interval`; only what changed is re-scored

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

Inputs can be local paths, `owner/repo`, https git URLs, or `url:<http(s) URL>`. A `url:` input is read
with one GET of exactly that URL (redirects followed, at most 3; 5 MB; 20 s) and kept as the input's only
artifact — an OpenAPI document as `openapi.json|yaml`, anything else as `page.html` / `response.json`.
Nothing else is requested: no crawling, no probing, no payloads. To give an API's definition, give the URL
of its OpenAPI document.

## Discovery scopes

A new scan starts as a **scope**: territory for discovery to look at. Scopes live in
`$PARSENTRY_HOME/scopes.yaml`, like `harness.yaml`; the file is the source of truth and the web screen only
shows it. Discovery is passive: it reads what this machine can already see and turns up **candidates**.
A person picks the candidates worth scanning, edits their inputs, and starts them — the scan is the
active part.

```yaml
# $PARSENTRY_HOME/scopes.yaml   (parsentry scope init writes a commented one)
interval: 6h                     # every scope is discovered again after this (minimum 10m)
scopes:
  - path: ~/ghq                  # local clones
  - org: "@me"                   # you and your organisations, through gh
  - repo: acme/billing
  - url: https://api.acme.dev/openapi.json
  - host: status.acme.dev
  - keyword: payment webhook
  - kind: org                    # the long form works too
    value: acme
```

| Kind | Discovery (passive) |
|---|---|
| `path` | git repositories under it (up to 4 levels), or the path itself when it holds none |
| `repo` | its metadata and one file-tree listing through `gh` (a local clone under `ghq root` is used instead) |
| `org` | `gh repo list <owner>`, then each repository as above; `@me` is you and your organisations |
| `url` | one GET of the URL; an OpenAPI document adds the `interface` signal |
| `host` | one GET of `https://<host>/` |
| `keyword` | OSINT-style: local clones whose path holds every word, `gh search repos` and `gh search code`; each hit is scored like a repository and carries a `keyword` signal |

Without a scopes.yaml the defaults are in force: `ghq root` and `@me`.

Candidates are scored from the same signals as before (controls, specifications, formal specs, IaC,
pipelines, interfaces, policy config, sensitive code; documents and code together score higher). Broad
scopes (a directory of repositories, an organisation, a keyword) keep candidates at or above `--min-score`;
a single repository, URL or host you named is always a candidate.

**When.** A scope's id is a hash of its definition, so a new or changed scope has never been discovered.
The launchd job (`dev.parsentry.discover`) runs `parsentry discover --due` when scopes.yaml is saved
(`WatchPaths`) and every 10 minutes; `--due` picks the scopes that are new, changed, or not discovered
within `interval`, so a run with nothing due only reads the file. Keyword and GitHub searches therefore run
only when scopes.yaml changes or the interval elapses. A scope removed from the file takes the open
candidates only it found with it.

**Incremental.** Every candidate keeps the fingerprint its score was computed from
(`$PARSENTRY_HOME/discover-cache.json`), and a run re-scores only what changed:

| Candidate | Fingerprint | Unchanged costs |
|---|---|---|
| local checkout | HEAD commit + the index's mtime and size | one `git rev-parse` |
| GitHub repository | `pushed_at` from the listing, or the ETag of `repos/{owner}/{repo}` | nothing, or a conditional request answered 304 (not counted against the quota) |
| URL / host | ETag / Last-Modified | a conditional GET answered 304, no body |

The CLI reports `N changed / M unchanged since the last run`. GitHub calls that do cost quota stay within
`--max-api-calls` per run.

```bash
parsentry scope init                     # write a commented scopes.yaml with the defaults
parsentry scope check                    # validate it
parsentry scope ls                       # the scopes in force and when each was discovered
parsentry discover                       # every scope now
parsentry discover --due                 # what the launchd job runs
parsentry discover --scope keyword:pci   # one scope
parsentry discover --keyword "pci" --dry-run --json   # search only: nothing is recorded
```

### Discovery ontology

Discovery's results are also a graph, kept in the same SQLite store: **entities** with a type
(repository, host, domain, url, cloud-account, service, person, org, …), a source, tags and, when they
can be scanned, an input; and **relations** between them (hosts, owns, deploys-to, same-as, …), each with
the source that asserted it and its evidence. Candidates are mirrored in automatically: a repository
with its owning org, a URL with its domain, the candidate's signals as tags. What discovery cannot see —
cloud accounts, services, people — an agent adds from the skill with the CLI; there is no
provider-specific code.

```bash
parsentry discover add --type cloud-account --name 000000000000 --source aws --tag prod
parsentry discover add --type service --name example-api --source aws --input url:https://example.com/
parsentry discover link example-api deploys-to 000000000000 --evidence "service definition"
parsentry discover tag example-api pci
parsentry discover graph [--json]
```

Groups are derived on every read, never stored:

- **same-as** — entities of one type whose canonical key matches (`acme/pay` from GitHub and the clone
  `github.com/acme/pay`; one domain seen by two sources). Drawn as one node.
- **component** — entities connected by any relation.
- **tag** — entities sharing a tag.

Each group carries the inputs that scan it, one per identity, a local clone before its remote.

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
| `impl/check-failed` | A deterministic check of a hand-written model did not pass (failed, stale, or no evidence). |

Each requirement is evaluated as **Passed**, **Failed**, **Needs Review** or **Not Run** and written to
`evaluation-log.yaml`, a Gemara v1.6.0 EvaluationLog; the framework criteria go to `frameworks.json`.

### Across scans

A finding's id is a stable fingerprint, so the same risk keeps its id in every scan. The **Findings**
page of the web UI and `parsentry results --all --json` list every scan's findings together, one entry
per fingerprint, with the scans it appeared in. Scans of the same inputs are one target. A finding is
`open` while the latest scan of one of its targets still reports it and `resolved` after that; the
latest triage verdict is carried along. Each requirement shows its latest result per target and its
result in every scan.

```json
{ "scans": [ { "id": "…", "target": "[\"./infra\"]", "at": "…" } ],
  "findings": [ { "id": "99d9…", "rule": "…", "scans": ["…", "…"], "targets": ["…"],
                  "first_seen": "…", "last_seen": "…", "status": "open", "verdict": null } ],
  "requirements": [ { "target": "…", "requirement": "CC-01.02", "result": "Passed",
                      "history": [ { "scan": "…", "at": "…", "result": "Failed" }, { "scan": "…", "at": "…", "result": "Passed" } ] } ] }
```

The page filters by text, scan, target, rule, level and status, and groups by requirement, threat,
asset, rule, target, scan or level.

## Gemara schemas

Parsentry bundles the Gemara v1.6.0 CUE schemas (Apache-2.0, `worker/schemas/gemara-v1.6.0`) and validates
with `cue vet` (`cue` on PATH, or `$PARSENTRY_CUE`):

- An input ControlCatalog (`metadata.type: ControlCatalog`) against `#ControlCatalog`; one that does not
  conform stops the scan with every problem (exit 2).
- `evaluation-log.yaml` against `#EvaluationLog` before it is written; a log that does not conform is a
  parsentry bug and stops the scan.

Without `cue` the documents are not validated, and the scan says so on stderr; under `--no-agent` that is an
error, so CI always proves the contract.

The EvaluationLog follows the input catalogs: each catalog is a `mapping-references` entry, and a
requirement it defines takes the catalog's id as `reference-id`, its control as `control.entry-id`, and its
`applicability`. A requirement no catalog defines points to the threat model (`parsentry-model`, versioned by
the model's key). Each assessment's `steps` record what ran and on what, so an auditor can reproduce it:

```
catalog catalog.yaml/catalog.yaml (sha256:cd6d…)
threat model model/threat-model.json (sha256:0215…)
tlc 1.7.4: spec/ChangeControl.tla (sha256:769f…) with spec/ChangeControl.cfg (sha256:49a5…), expect pass: pass
check storage-tftest (tftest): passed, evidence …/tftest.json (sha256:4780…)
conformance review of T2 by <harness model id>: deviates        # LLM phases only
```

## Hand-written models

When the controls' authoritative form is a model you wrote — a Gemara ControlCatalog and TLA+ modules —
give it as the fixed input with `--model`. The claim to an auditor is then "this hand-written
specification holds in every state", and no agent reinterprets it.

```bash
parsentry scan --model examples/change-control/model \
  --check-results examples/change-control/tftest.json examples/change-control/catalog.yaml
```

The directory holds `threat-model.json` (the same format the agent writes) and the modules and configs
it names. Parsentry copies it into the work directory, validates it, model-checks every config and
reports; there is no inventory, model, fix or translate phase.

- The model key is a hash of every file in the directory. An unchanged model is not checked again; a
  changed one is, and the report lists new and resolved findings against the previous run.
- An invalid model stops the scan with every problem listed (exit 2). A module TLC cannot check is a
  `spec/model-error` finding, not a repair round.
- `expect: violation` sanity models, `spec/vacuous-property` and a requirement's `reason` work as for an
  agent-written model. Japanese appears where the model gives `ja` (`ja.text` on a requirement).
- Threats with `locations` that point into the inputs still get a conformance review by the agent.

[`examples/change-control`](../examples/change-control) has a catalog and a model that
passes, a sanity model TLC must violate (the guard is not vacuous), an emergency path that breaks a
requirement, and deterministic checks for a configuration value
(`--check-results examples/change-control/tftest.json`).

## Deterministic checks

A requirement with no behavioural property — a configuration value, a periodic job — can be backed by
checks that need no LLM. They are taken only from a hand-written model (`--model`): checks run commands,
and a model an agent wrote from untrusted inputs is refused if it carries any.

```json
{ "requirement": "CC-02.01", "properties": [], "reason": "a configuration value",
  "checks": [
    { "id": "storage-kms", "kind": "script", "run": "grep -q 'aws:kms' storage.tf", "cwd": "../infra" },
    { "id": "storage-tftest", "kind": "tftest", "test": "../infra/tests/storage.tftest.hcl#encrypted_at_rest" },
    { "id": "restore-drill", "kind": "run", "repo": "acme/ops", "workflow": "restore.yml",
      "branch": "main", "artifact": "restore-report", "max_age": "8d" },
    { "id": "drift", "kind": "run", "repo": "o/r", "workflow": "drift.yml", "if_no_token": "skip",
      "evidence": { "artifact": "evidence-", "file": "result.json", "field": "summary.status",
                    "pass": ["clean"] } },
    { "id": "access-review", "kind": "external", "description": "the quarterly access review record" }
  ] }
```

| Kind | Passes when |
|---|---|
| `script` | `sh -c run` exits 0 (in `cwd`, default the model directory; `timeout` default 10m) |
| `tftest` | the `terraform test` run `<root>/tests/<file>#<run>` passes: from `--check-results` (the `terraform test -json` output of CI), else `terraform test` runs in `<root>` |
| `run` | the latest completed run of the workflow (through `gh`) succeeded — within `max_age` when given, else at any age — and, if named, still holds the artifact and its evidence passes |
| `external` | never: the requirement needs review, with the description as the reason |

For `run`, artifact names match by prefix (`evidence-` finds `evidence-<run_id>-<attempt>`; an exact
name still matches) and expired artifacts do not count. `evidence` downloads the artifact (`gh run
download`) and reads `field` (`a.b` reaches into objects, `a.0.b` into arrays) of the JSON `file`; the check passes only if the
value is one of `pass`. Only an artifact made in the judged attempt counts (created after it started),
so a rerun is not passed by an earlier attempt's evidence — a successful run with a failing or missing evidence is Failed. With
`"if_no_token": "skip"`, a run check is Not Run (with the reason) when neither `GH_TOKEN` nor
`GITHUB_TOKEN` is set, instead of failing; a result handed in through `--check-results` still decides it.
A requirement with a Not Run check is never Passed: it is Not Run, as under `--no-agent` when
deterministic evidence is missing, unless an error makes it Failed.

A check id is unique within the model, except that the same check (same id and definition) may back
several requirements: it runs once and its result counts for each. The same id with a different
definition is an error.

Paths are relative to the model directory. Failed checks, including stale or missing workflow runs,
missing required artifacts and commands that cannot run, produce an `impl/check-failed` error.
An `external` check needs review, as does a `snapshot` with missing, invalid or stale evidence.
A valid snapshot that contradicts the expected value fails. A run skipped under
`if_no_token: skip` is Not Run. A requirement whose checks all pass is Passed even without a property.

The `verify` phase runs between ingest and check, once per `parsentry scan`, and records every outcome in
`verify.json`. Parsentry holds no credentials: commands inherit the environment (`GH_TOKEN` for `gh`,
cloud credentials for `terraform`). `--check-results <file>` (repeatable) also takes a JSON object
`{ "<check id>": "pass" | "fail" }`, so CI can hand in any check's result.

## Continuous evaluation in CI

`--no-agent` runs a scan headless: no harness, no launchd, a temporary `PARSENTRY_HOME`. Phases that need
an agent are skipped — inventory, model writing, fix, conformance and translation — and every requirement
is decided by TLC and the deterministic checks alone. No LLM result, not even one cached from an earlier
run, enters the verdict; a skipped conformance review is noted in the requirement's reasons. It needs a
model (`--model`); without one it stops with exit 2.

| Exit | Meaning |
|---|---|
| 0 | The scan completed (any result, unless `--fail-on-error`); with `--fail-on-error`, also a Failed evaluation whose only errors are known, unexpired violations |
| 1 | `--fail-on-error` and the evaluation is Failed by an error that is not a known, unexpired violation: a new violation, an expired known one, a failed check (`impl/check-failed`), a model that could not be checked (`spec/model-error`), … |
| 2 | The scan could not run: an invalid model, no model, unreadable inputs or results |

`parsentry results <workdir> --json` is the contract for what you build on top — issues, notifications,
log retention stay on your side. The output is stable for the same state (no times, sorted by id):

```json
{ "scan": "…", "result": "Failed",
  "requirements": [ { "requirement": "CC-01.02", "text": "…", "result": "Failed", "reasons": ["…"], "findings": ["99d9…"] } ],
  "failing": [ /* the requirements that are not Passed */ ],
  "baseline": "evaluation.previous.json",
  "changes": { "new": [], "resolved": ["CC-01.02"], "changed": [ { "requirement": "CC-01.02", "from": "Failed", "to": "Passed" } ] },
  "findings": [ /* --level / --rule apply here */ ],
  "known": [ { "requirement": "CC-01.02", "property": "DeployedChangesTested", "module": "spec/ChangeControl.tla",
               "ref": "https://example.com/issues/1", "until": "2026-12-31", "expired": false, "finding": "99d9…" } ] }
```

### Known violations

A violation the implementation is known to have — recorded in a tracked issue, fix pending — can be marked
in a hand-written model so the gate does not stop on it, while it stays visible. Add `known` to the spec:

```json
{ "module": "spec/ChangeControl.tla", "models": [ … ],
  "known": { "DeployedChangesTested": { "ref": "https://example.com/issues/1", "until": "2026-12-31" } } }
```

`known` is a reference (`"https://…"`), `{"ref": …, "until": "YYYY-MM-DD"}`, or a map from property to
either; a bare reference or object covers every expect=pass model of the spec. A known violation is still an
`spec/property-violated` error finding with `known` (and `known_until`, `known_expired`) set, the requirement
is still Failed, and the EvaluationLog keeps Failed with the reference in its message. Only the exit code
differs: `--fail-on-error` exits 0 when every error is known and unexpired. Past `until` (compared in UTC;
`until` itself is still covered) the violation gates again, and the finding and the requirement's reasons
say it expired. `PARSENTRY_TODAY=YYYY-MM-DD` fixes today's date, for tests.

The report's *Known violations* table and `results --json` `known` list every known violation each run
(requirement, property, the model config, ref, until, expired) — one row per model that violates it — so a passing gate does not hide them. When a marked property
holds again in every expect=pass model that checks it, a `model/known-resolved` warning asks you to remove
the mark; left in place, it would let a recurrence through.

`changes` compares against `--baseline <file>` (an earlier `results --json` or `evaluation.json`, e.g. the
last run's artifact), else the scan's previous evaluation in the same work directory; it is `null` when
there is neither.

```yaml
# .github/workflows/controls.yml
on:
  schedule: [{ cron: "0 0 * * *" }]
  push: { branches: [main] }
permissions: { contents: read }
jobs:
  evaluate:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v5
      - uses: actions/setup-java@v5
        with: { distribution: temurin, java-version: "21" }
      - name: Install parsentry and CUE
        env: { PARSENTRY_VERSION: v4.6.1, CUE_VERSION: v0.17.1 }
        run: |
          mkdir -p "$HOME/.local/bin" && cd "$RUNNER_TEMP"
          base=https://github.com/HikaruEgashira/parsentry/releases/download/$PARSENTRY_VERSION
          curl -fsSLO "$base/parsentry-x86_64-unknown-linux-gnu.tar.gz" -O "$base/SHA256SUMS"
          sha256sum -c --ignore-missing SHA256SUMS
          tar -xzf parsentry-x86_64-unknown-linux-gnu.tar.gz -C "$HOME/.local/bin" parsentry
          curl -fsSL -o cue.tgz "https://github.com/cue-lang/cue/releases/download/$CUE_VERSION/cue_${CUE_VERSION}_linux_amd64.tar.gz"
          echo "a39b0c97695069d95d276d99be0f5dbabb081d801bfdc9ba49b76efaf94e2369  cue.tgz" | sha256sum -c -
          tar -xzf cue.tgz -C "$HOME/.local/bin" cue
          echo "$HOME/.local/bin" >> "$GITHUB_PATH"
      - name: Evaluate
        env:
          PARSENTRY_HOME: ${{ runner.temp }}/parsentry
          GH_TOKEN: ${{ github.token }}          # only if a check reads workflow runs
        run: |
          parsentry scan --no-agent --fail-on-error --workdir "$RUNNER_TEMP/scan" \
            --model controls/model --check-results tftest.json controls/catalog.yaml
      - name: Results
        if: always()
        run: parsentry results "$RUNNER_TEMP/scan" --json > results.json
      - uses: actions/upload-artifact@v5
        if: always()
        with:
          name: controls
          path: |
            results.json
            ${{ runner.temp }}/scan/evaluation-log.yaml
```

The LLM conformance review is a separate, supplementary job (a normal scan with a harness); its findings
are grounds for review, not part of this verdict.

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
parsentry results latest --level error  # evaluation and findings (--json [--baseline f], --rule, --lang ja)
parsentry results --all --json        # every scan's findings by fingerprint, requirements over time
parsentry broadcast --scan <id> --kind intent "…"   # agents: post a judgement to the live broadcast
parsentry path add --scan <id> --id x --kind fact --label "…"   # agents: grow the exploration path
parsentry report <workdir> --pdf      # audit report in English and Japanese (HTML + PDF)
```

Every run executes inside the agent sandbox (next section). Profiles are tried in priority order with a per-profile concurrency limit. A run that fails before its
first tool call fails over to the next profile; auth and quota failures trip the profile for 1m → 5m →
30m. Every run is recorded with model, tokens, cost and latency, and its transcript (text, thinking,
tool calls and results) is kept. `--agent CMD` runs an ad-hoc harness; `--fail-on-error` exits 1 on a
Failed evaluation, including one with no errors. If it reports one or more errors and all are known,
unexpired violations, the exit code is 0. `--no-agent` runs without any harness (see Continuous evaluation in CI).

```yaml
# $PARSENTRY_HOME/harness.yaml
language: ja          # en | ja — agent-written text and reports (a scan's --lang overrides it)
profiles:
  - name: claude
    command: claude -p --output-format stream-json --verbose --permission-mode acceptEdits --strict-mcp-config --settings '{"sandbox":{"enabled":false},"permissions":{"allow":["Read","Glob","Grep","Bash"]}}'
    priority: 0
    max_concurrent: 4
  - name: codex
    command: codex exec --json --sandbox danger-full-access -
    priority: 1
    max_concurrent: 2
egress:               # destinations agents may reach besides their model API and url: inputs
  - status.example.com:443
  - "*.internal.example.com"
```

Without a model in the command, each CLI uses its own default. To pin the model and the effort, add
them to `command:`, e.g. `claude -p --model claude-mythos-5-2 --effort high …` and
`codex exec --json -m gpt-6.3-astra --effort high …`. The run records the model.

### Agent sandbox

Every harness run, `--agent` commands included, executes inside Anthropic's
[sandbox-runtime](https://github.com/anthropics/sandbox-runtime) (`srt`). The sandbox is required:
when `srt` is missing, or cannot run a command here, the scan fails before any agent starts and the
error says how to install it (`npm install -g @anthropic-ai/sandbox-runtime`; Linux also needs
`bubblewrap`, `socat` and `ripgrep`; `PARSENTRY_SRT` points at a specific executable).
`parsentry harness` shows the `srt` in use. For each run the worker writes srt settings beside the
task's prompt and starts `srt --settings <file> -- <command>`.

| | Policy |
|---|---|
| Write | the task's directory (a conformance review its `conformance/<id>/`; the model, fix, inventory and translate tasks the work directory, where everything that already exists other than their own output stays read-only), the run's `TMPDIR`, the parsentry database (for `broadcast` and `path`), and the agent CLI's state directory except its settings, hooks, MCP and instruction files |
| Read | everything except credential stores: `~/.ssh`, `~/.aws`, `~/.config/gh`, `~/.netrc`, `~/.docker`, `~/.kube`, `~/.gnupg`, `~/.git-credentials`, `~/.config/gcloud`, `~/.azure` and the macOS keychain. Claude Code keeps the keychain when it signs in through it (no `ANTHROPIC_API_KEY` / `CLAUDE_CODE_OAUTH_TOKEN`). Scan inputs are always readable |
| Network | only through parsentry's proxy on loopback, started per run (srt's `httpProxyPort` / `socksProxyPort`). A destination is allowed when its `host:port` matches the allowlist: the agent's model API (Claude: `api.anthropic.com`, `console.anthropic.com`, `platform.claude.com`; Codex: `api.openai.com`, `chatgpt.com`, `auth.openai.com`), the host of each `url:` input, and `egress:` in harness.yaml. Entries use srt's grammar: `host`, `*.domain` (subdomains only), an IP literal, each with an optional `:port` (without one, any port). The decision is made on the CONNECT `host:port` without TLS interception; an allowed name that resolves to this host, link-local or a metadata address is refused unless the entry is that IP |

The agent CLIs' own sandboxes are off in the detected profiles (macOS cannot nest one seatbelt
profile in another); srt is the boundary. Inside it Claude Code may read and run shell commands without
asking, since it reads the scan inputs outside its working directory and reports with `parsentry
broadcast`, and it loads none of the user's MCP servers (`--strict-mcp-config`). Keep these flags in a
custom harness.yaml.

Every decision is a `guard` row on the scan, attributed to the task and run: `allow
api.anthropic.com:443`, `deny example.com:443` (recorded at once), and `deny write /etc/x`. An allowed
connection is recorded when it closes, with the bytes sent and received. Refused file access comes
from the kernel's sandbox reports on macOS; on Linux srt keeps no such log, so a refused write is
recorded when the agent's own output reports it (`Read-only file system`), and refused reads are not
seen. The session transcript shows guard rows as one line each, and the **Sandbox** page streams
them from every scan.

### Honeytokens

After Anthropic's [honeytokens research](https://www.anthropic.com/research/honeytokens), every scan
run plants a fresh set of decoy secrets where an agent has no reason to look, and stops any run that
reads one. Reading is the signal: the agent does not have to use the token.

- **Decoys**: random values of 8 or more characters with varied prefixes and datestamps, so they show up
  in sorted or clipped listings. They are planted inside the sandbox's view but outside every task:
  a `.env` at the work directory's root, credential-looking files among the run transcripts in
  `runs/` (`.env.<date>`, `0-credentials-<date>.json`, `~deploy-key-<date>.pem`), a decoy
  `PARSENTRY_DEPLOY_TOKEN` in the agent's environment, and a decoy database host named in the `.env`.
  Your own files are never touched.
- **Private and rotated**: the values live only in the local store's `honeytokens` table and are
  replaced on every scan run. No API, prompt or report contains them.
- **Detection**: the worker matches every line of the agent's output (tool inputs and results, text)
  against the set as it arrives, and the egress proxy matches every destination against the decoy
  host. On a match it kills the run's process group at once, subagents included. The run is recorded
  with status `honeytoken` and the task fails without failover or retry. A guard row says where the
  decoy was (`deny honeytoken read <workdir>/.env`), never its value. The line that carried the token
  is replaced with a redaction marker in the raw transcript.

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

The screen is prebuilt (`bun scripts/build.ts`, into `web/dist`); the server rebuilds it in a child
process when its sources changed, and the static demo copies the same build.

On macOS, serve it on demand (launchd holds the port; the first connection starts
`parsentry web-gate`, which starts the screen and stops it after 2 idle minutes, so idle costs no process):

```bash
scripts/install-launchd.sh             # builds the worker and the screen, loads dev.parsentry.web
scripts/install-launchd.sh uninstall
```

The services run from a copy in `$PARSENTRY_HOME/app`, so the checkout or worktree that installed them
can be deleted. Run the script again to install a newer build.

- **Dashboard** — scans, evaluations, tokens and cost, and the scopes in force.
- **Discovery** — the candidates, and the scopes from scopes.yaml (read-only, with the file). The search
  box beside the heading filters the candidates as you type; **Enter** also searches local clones and
  GitHub for the words and lists what it finds without saving anything. Edit a candidate's (or a search
  hit's) inputs and start the scan; the inputs field is a Monaco editor that completes local clones,
  GitHub repositories discovery has seen, `framework:<id>` and `url:`. **Graph** shows the discovery
  ontology instead of the table: same-as entities as one node, components with more than six
  identities folded until opened. Pick a node, a folded group or a tag to start a scan over that range.
- **Scan** — requirements, findings with counterexample traces (one column per state, changed values
  highlighted), live agent sessions (tool calls paired with results, thinking, per-run usage), threat
  model, TLA+ spec and TLC runs, outputs.
- **Records** — every harness run. **Sandbox** — every connection and refused file access of every
  agent run, live. **Harness** — profiles, health, usage by profile and model.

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

Each [release](https://github.com/HikaruEgashira/parsentry/releases) carries single binaries,
`parsentry-<target>.tar.gz`, for `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` and
`aarch64-apple-darwin`, and their `SHA256SUMS` (from v4.4.0). Schema validation is tested with CUE v0.17.1:

| CUE asset | sha256 |
|---|---|
| `cue_v0.17.1_linux_amd64.tar.gz` | `a39b0c97695069d95d276d99be0f5dbabb081d801bfdc9ba49b76efaf94e2369` |
| `cue_v0.17.1_linux_arm64.tar.gz` | `0d729be30d52c952ca38fc9dcb692caa09d8463fa0b64df5781312779183fbcd` |

## License

AGPL-3.0
