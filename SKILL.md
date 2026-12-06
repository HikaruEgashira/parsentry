---
name: parsentry
description: >
  Use this skill when the user wants a threat model or a security / governance
  assessment of a system from its controls, specifications, design documents,
  infrastructure, pipelines or code. Parsentry has the agent write the threat
  model as a TLA+ specification, model-checks every requirement with TLC, and
  reports design risks with counterexample traces. Triggers: threat model,
  security design review, controls assessment, SOC 2 / ISO evidence, formal
  verification of a design, "parsentry", 脅威モデリング, 統制評価, 仕様のリスク.
compatibility: Requires parsentry CLI (cargo install parsentry), Java 11+, and git.
metadata:
  author: HikaruEgashira
  version: "4.0"
allowed-tools: Bash(parsentry:*) Read Write Edit Agent Glob Grep
---

# Parsentry

`parsentry scan <inputs…>` is the only command. Inputs are any mix of paths, `owner/repo` and git URLs.
Run `parsentry setup` once if TLC is not installed.

Each run prints the prompt for the next phase. Do what the prompt says — it names every file to read
and to write — then run the command the prompt ends with. Repeat until the output contains
`PARSENTRY_SCAN_COMPLETE`, then summarise `report.md` for the user: the evaluation, each Failed
requirement with its counterexample in one sentence, and the non-conformances.

Phases: **model** (write `threat-model.json` and TLA+ specs) → **fix** (only if TLC cannot parse the
spec) → **conformance** (one subagent per listed prompt, in parallel) → report.

Never weaken a property to make TLC pass. A violation is the result the user wants to see.
