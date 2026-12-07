---
name: parsentry
description: >
  Use this skill when the user wants a threat model or a security / governance
  assessment of a system from its controls, specifications, design documents,
  infrastructure, pipelines or code. Parsentry has you write the threat model
  as a TLA+ specification, model-checks every requirement with TLC, and reports
  design risks with counterexample traces. Triggers: threat model, security
  design review, controls assessment, SOC 2 / ISO evidence, formal verification
  of a design, "parsentry", 脅威モデリング, 統制評価, 仕様のリスク.
compatibility: Requires parsentry CLI (cargo install parsentry), Java 11+, and git.
metadata:
  author: HikaruEgashira
  version: "4.0"
allowed-tools: Bash(parsentry:*) Read Write Edit Agent Glob Grep TaskCreate TaskUpdate
---

# Parsentry

Parsentry runs on this machine. Its state (scans, tasks, runs, activity) is in the local
store that the web screen (`bun web/src/server.ts`, http://127.0.0.1:8766) renders. You are
the harness: parsentry prints what to do, you do it, parsentry checks it.

## Goal

Restate the goal first: which inputs describe the system, and what the user wants to know
(e.g. "can the release pipeline satisfy the change-management controls?"). Every phase
serves that question.

## Progress todos

At the start, create one task per phase with TaskCreate — `model`, `check`, `conformance`,
`report` — and keep their status current with TaskUpdate. The first task's description starts
with `目標:` and restates the goal.

## Loop

1. Run `parsentry setup` once if TLC is missing (`parsentry scan` reports it).
2. Run `parsentry scan <inputs…>`. Inputs are any mix of paths, `owner/repo`, git URLs and
   `url:<http(s) URL>` (fetched once, e.g. an OpenAPI document).
3. Do exactly what the printed prompt says. It names every file to read and to write with
   absolute paths, and ends with the command to run next.
4. Run that command. Repeat until the output contains `PARSENTRY_SCAN_COMPLETE`.

When the user already has a hand-written threat model (a directory with `threat-model.json` and its
TLA+ modules), run `parsentry scan --model <dir> <inputs…>` instead: the model is used as written, so
there is no model or fix phase, and you never edit it. Its deterministic checks (`checks` in the
traceability) run without you; never add checks to a model you write.

The command decides the phase from state; never pick a phase yourself, never edit files under
the work directory other than the ones a prompt tells you to write.

## Phases

- **inventory** — Enumerate the system's assets from code, IaC and interface definitions:
  services, every endpoint (`METHOD /path`, GraphQL operations, webhooks, consumers), every
  database table, queues, buckets, jobs, functions, secrets. For each, record whether it handles
  personal data, which categories, which operations, and where it is defined. Be exhaustive for
  endpoints and tables; never invent assets the inputs do not show. Grep for routers, decorators,
  ORM models, migrations and IaC resources rather than reading files one by one.
- **model** — Write `threat-model.json` and the TLA+ modules and configs. If the prompt lists
  problems with the current model, fix every one in a single pass.
  - Model the design the inputs describe, including the paths they mention in passing
    (hotfixes, manual overrides, break-glass access, drift remediation).
  - Model each guard as a CONSTANT, set the `expect: pass` config to the values the
    implementation actually uses, and add one sanity model per guard that TLC must refute.
  - **Never weaken a property, remove it from a config, or change constants away from the
    implementation to make TLC pass.** A violation is the result the user needs.
- **fix** — Only syntax, undefined symbols, unbounded state spaces and mismatched constants.
  The same "never weaken" rule applies.
- **conformance** — The output lists one prompt file per threat and one per service of the
  inventory (`assets-<service>`): the latter asks, for each asset and each requirement that applies
  to it (for example a privacy policy's collection, retention, sharing, deletion and access rules),
  whether the asset complies, violates or cannot be told, with the artifact and line as evidence. Launch one subagent per
  prompt, in parallel, named `parsentry_<threat id>_conformance` (lowercase, `_` for other
  characters). Open each brief with the goal and pass the prompt file path rather than its
  text. Each subagent writes the result file its prompt names. You own their results: read
  every result file and check each cited artifact and line yourself before re-running.
  Re-run a failed review with a fresh subagent given the original prompt and the prior result.

## Broadcast and exploration path

People follow a scan live on the web screen. Every prompt the scan writes ends with a
"Broadcast and exploration path" section; you and each subagent follow it:

- `parsentry probe [--expect-refusal] <GET|HEAD|OPTIONS> <url>` — only when the prompt lists targets selected for active
  verification; one request through parsentry, cited as `PROBE <METHOD> <url> → <status>`. Never reach targets otherwise.
- `parsentry broadcast --scan <workdir> --kind intent|fact|decision|hint|question "<one line>"`
  when you decide what to examine next, establish a fact (cite `file:line`), reach a verdict,
  or leave a lead.
- When you find something new to explore (an entry point, a trust boundary, a guard, a data
  flow, a suspected deviation), add it as a node:
  `parsentry path add --scan <workdir> --id <short-id> --kind intent|fact|finding|hint --label "…" [--from <node>] [--rel spawns|yields|proves|derived_from]`.
  Settle it later by adding the same id with `--state confirmed|dismissed`;
  `parsentry path show --scan <workdir>` lists the ids so far. The scan adds a node per phase
  and per task itself.

Pass `--task <task id>` (the prompt's threat id, `inventory`, `model`, …) so each line is
attributed; under the harness `PARSENTRY_TASK` and `PARSENTRY_SCAN` are already set. Post the
steps that change what is examined or concluded, not every file opened.

## Report

When `PARSENTRY_SCAN_COMPLETE` appears, read `report.md` from the printed work directory and
tell the user:

1. The evaluation (Passed / Failed / Needs Review / Not Run counts).
2. Each Failed requirement: the violated property and its counterexample in one sentence
   (the steps that lead to the violation), and whether conformance confirmed it in code.
3. Non-conformances with `artifact:line`, and the assets that fail — especially those handling
   personal data — with the requirement each one violates.
4. What evidence is missing (Needs Review), so the user knows what to provide next.

Point to `findings.sarif.json` and `evaluation-log.yaml` (a Gemara v1.6.0 EvaluationLog, validated
with `cue` when it is installed) for tooling, and to the web screen for
the counterexample tables.

Every artifact is bilingual. When you write the model or a review, put the English text in its
usual field and the same text in Japanese in a `ja` object beside it (`ja.summary` on the model,
`ja.title` / `ja.description` on each threat, `ja.title` / `ja.message` on each finding). The scan
writes `report.en.md`, `report.ja.md` and `audit-report.{en,ja}.html`; `report.md` is in the
user's language.

A scan whose work directory is new starts from the latest complete scan of the same targets
(frameworks may differ): its model is the baseline to update, so re-scan with added frameworks
instead of starting over.

To read results later from the terminal: `parsentry scans` lists scans, and
`parsentry results [<scan id>|<workdir>|latest] [--level error] [--rule <rule>] [--lang ja] [--json]`
prints the evaluation per requirement and the findings (`--json` for tools: one object with the
requirements, the ones not passing, the changes against `--baseline <file>` or the previous run, and the
findings).

When the user asks for an audit report, or the report goes to an auditor, run
`parsentry report <workdir> --pdf` and hand over `audit-report.en.pdf` and `audit-report.ja.pdf`.
They have a cover, the scope with each input's SHA-256, the report, and an attestation listing
the digests of the machine-readable record. Without Chrome, Chromium or Edge (or
`$PARSENTRY_CHROME`), give the HTML files; they print to PDF from any browser.

## Discovery scopes

When the user wants parsentry to find what to scan rather than naming it, the scopes are in
`$PARSENTRY_HOME/scopes.yaml` (`parsentry scope init` writes one; `parsentry scope check` validates it).
Edit that file — `- path: …`, `- repo: owner/repo`, `- org: owner`, `- url: …`, `- host: …`,
`- keyword: …` — and run `parsentry discover`. Discovery is passive (local files, public metadata
through `gh`, one GET per URL) and records candidates; `parsentry discover --json` lists them, and
`parsentry discover --keyword "<words>" --dry-run --json` searches without recording anything.
Scanning a candidate is active: confirm with the user which candidates to scan, then run
`parsentry scan` with the candidate's inputs.

### Discovery ontology

What discovery finds is a graph of typed, tagged entities and relations with evidence. Candidates
are mirrored in on their own (a repository with its owning org, a URL with its domain); add what
discovery cannot see — cloud accounts, services, hosts, people — from what you can read with the
user's tools (for AWS, the read-only CLI the user already has). Never write credentials or account
secrets into names, tags or evidence.

```bash
parsentry discover add --type cloud-account --name <account-id> --source aws --tag prod   # prints the id
parsentry discover add --type service --name <name> --source aws --input url:https://…    # --input: scannable
parsentry discover link <service-id> deploys-to <account-id> --evidence "<record that shows it>"
parsentry discover tag <id> pci            # --remove to drop a tag
parsentry discover graph --json            # nodes, edges, groups (same-as / component / tag) with inputs
```

Types: repository, host, domain, url, cloud-account, service, person, org. Relations: hosts, owns,
deploys-to, same-as (others are allowed; lowercase). Entities of one type with the same canonical key
(a GitHub repository and its clone, one domain from two sources) are joined by a derived `same-as`;
you do not link them. Each group in `graph --json` carries the `inputs` to scan it (one per identity,
a local clone before its remote): confirm the range with the user, then `parsentry scan <inputs…>`.

## Unattended runs

`parsentry scan --harness <inputs…>` drives the local harness pool (claude / codex on PATH, or
`$PARSENTRY_HOME/harness.yaml`) without you. Use it when the user asks for a background scan;
then watch progress with the web screen or `parsentry harness` instead of re-running `scan`.

Every harness run executes inside Anthropic's sandbox-runtime (`srt`); there is no unsandboxed
mode. If `srt` is missing the scan stops before any agent starts and says how to install it
(`npm install -g @anthropic-ai/sandbox-runtime`; on Linux also bubblewrap, socat and ripgrep). An
agent under the harness can write only its task directory, can not read credential stores
(`~/.ssh`, `~/.aws`, `~/.config/gh`, …), and reaches the network only through parsentry's logging
proxy: its model API, the scan's `url:` inputs and the `egress:` entries of harness.yaml. Every
connection and every refused file access is a `guard` row on the scan and on the Sandbox page.
In skill mode (you are the harness) your own sandbox applies instead.

Each scan run also plants honeytokens, decoy secrets outside every task (after Anthropic's
[honeytokens research](https://www.anthropic.com/research/honeytokens)). A harness run that reads one
is stopped at once and its task fails as `honeytoken`. Read only what your prompt names: the inputs, and
the files in your task directory.
