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

[Setup](skills/setup-parsentry/SKILL.md) · [Guide](docs/guide.md) · [Architecture](docs/architecture.md) · [Scanning skill](SKILL.md) · [Releases](https://github.com/HikaruEgashira/parsentry/releases) · AGPL-3.0

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/concept-dark.svg">
  <img src="docs/images/concept.svg" alt="How parsentry relates promises, the system and its findings">
</picture>

## Rechecking operational evidence

The optional [standalone collector](collector/README.md) stores authenticated snapshots in private R2 or S3. It does not evaluate controls. For its flat facts, use the import procedure there and a pointer such as `/facts/gate_before_action` instead of the nested example below.

In a trusted `--model` directory, add a check to a requirement's `traceability[].checks`:

```json
{"id":"approval-gate","kind":"snapshot","file":"facts.json","pointer":"/approval/gate_before_action","equals":true,"max_age":"24h"}
```

Have a trusted collector write `facts.json` beside `threat-model.json`, for example:

```json
{"observed_at":1797120000,"approval":{"gate_before_action":true}}
```

Use the actual observation time (UTC Unix seconds, integer), not the rescan time. Omit unknown observations or use `null`; never infer approval from a missing record. Run `parsentry scan --model controls --no-agent` again after collection. Snapshots are read again even in the same process and cannot be overridden by `--check-results`.

- `pointer` is a JSON Pointer starting with `/` (up to 512 bytes). `equals` accepts a boolean, number or nonblank string (up to 4096 bytes). Values are not coerced or executed. Use separate checks for independent facts.
- A matching scalar passes; a different scalar of the same type fails. Missing, null, wrong-type, malformed, future or stale evidence requires review. `max_age` is a positive integer followed by `s`, `m`, `h`, `d` or `w`; the boundary is inclusive.
- Use a regular JSON file (up to 1 MiB; basename only, ASCII letters, digits, `.`, `_`, `-`, ending in `.json`). Fixed model trees must not contain symlinks or special files. The scanner copies model files into its work directory: use redacted records, not raw secrets.
- `verify.json` records the filename and SHA-256 of the bytes evaluated when available. This identifies the snapshot, not the authenticity or completeness of its source. Trust the collector and model separately; other check kinds such as `script` can run commands.

A `run` check reads the latest completed run of a workflow. When the workflow leaves its evidence only on the runs that act (an apply that runs only for a change), let the check read the newest run that holds it; the latest run must still have succeeded:

```json
{"id":"org-apply","kind":"run","repo":"o/r","workflow":"terraform.yml","branch":"main","if_no_token":"skip",
 "evidence":{"artifact":"apply-evidence-","file":"apply-evidence.json","field":"status","pass":["applied","nothing_to_apply"],"newest_holding":true}}
```

## Intent

- Promises become properties
- The code is specified too
- Every asset answers for itself
- Any input, any framework
- It improves itself
- At scale, on your machine

### Assets against a privacy policy

![Assets](docs/images/scan-assets.png)

### A broken requirement, as a counterexample

![Trace](docs/images/scan-findings.png)

### Discovery

![Discovery](docs/images/discovery.png)

### Agent sessions

![Sessions](docs/images/scan-sessions.png)

![Parsentry social preview](docs/images/social-preview.png)
