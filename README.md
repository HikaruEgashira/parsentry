<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./logo-dark.svg">
  <img width="200" src="./logo.svg" alt="Parsentry">
</picture>

# Parsentry

**Recursively Self-improving Security for "Governance at Scale"**

[日本語](README.ja.md) · [Site](https://hikaruegashira.github.io/parsentry/) · [Live demo](https://hikaruegashira.github.io/parsentry/demo/)

</div>

![Parsentry](docs/images/scan-overview.png)

## Get started

Open your coding agent and paste:

```text
https://github.com/HikaruEgashira/parsentry/blob/main/skills/setup-parsentry/SKILL.md を読み、parsentry をこの端末に導入して常時起動し、自動探索で見つかったスキャン候補を報告してください。
```

[Setup](skills/setup-parsentry/SKILL.md) · [Guide](docs/guide.md) · [Scanning skill](SKILL.md) · [Releases](https://github.com/HikaruEgashira/parsentry/releases) · AGPL-3.0

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/concept-dark.svg">
  <img src="docs/images/concept.svg" alt="How parsentry relates promises, the system and its findings">
</picture>

Security reviews ask one question in many forms: *does the system do what we promised?* The promise is
written in controls, privacy policies and design documents. The system is written in code,
infrastructure and pipelines. Parsentry closes the distance between the two.

## Intent

- **Promises become properties.** Every requirement — a SOC 2 criterion, a line of a privacy policy,
  a design invariant — becomes a property of a formal model of the system. A model checker either
  proves it over every reachable state or returns the exact sequence of steps that breaks it. A risk
  is a trace you can replay, not an opinion.
- **The code is specified too.** Parsentry models what the code actually does, not what the documents
  say it does. Where the two disagree, that disagreement is the finding.
- **Every asset answers for itself.** Services, endpoints and database tables are enumerated, and each
  one that handles personal data is judged against each rule that applies to it, with the line that
  proves it.
- **Any input, any framework.** Repositories, Office documents, PDFs, IaC, API definitions and
  catalogs go in together. Frameworks are inputs as well — SOC 2, ISO/IEC 42001, FedRAMP, SLSA, NIST
  SP 800-207 and more, or your own.
- **It improves itself.** People confirm or dismiss findings; those verdicts shape every later scan.
  Previous models seed the next one, and the scanner proves its own properties are not vacuous.
- **At scale, on your machine.** Discovery drafts scan candidates across your repositories and
  organisations. Scans run with the agent harness you already use, in parallel, recorded down to
  every tool call, token and dollar. Nothing leaves your machine that your harness does not send.

| Assets against a privacy policy | A broken requirement, as a counterexample |
|---|---|
| ![Assets](docs/images/scan-assets.png) | ![Trace](docs/images/scan-findings.png) |

| Discovery | Agent sessions |
|---|---|
| ![Discovery](docs/images/discovery.png) | ![Sessions](docs/images/scan-sessions.png) |

![Parsentry social preview](docs/images/social-preview.png)
