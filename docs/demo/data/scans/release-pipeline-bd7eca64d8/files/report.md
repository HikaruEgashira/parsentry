# Parsentry report: release-pipeline

GitHub Actions pipeline that checks pull requests, merges to main under a ruleset, and deploys main to AWS via OIDC role assumption; a scheduled drift check tracks out-of-band changes in Issues. Trust boundaries: PR author to CI, CI to the AWS deploy role, maintainer manual dispatch to production, and out-of-band operators to production.

**Evaluation: Failed** — 4 requirements: 0 Passed, 2 Failed, 2 Needs Review, 0 Not Run

## Requirements

| Requirement | Result | Why |
|---|---|---|
| RP-01.01 — A pull request's job MUST NOT obtain production deploy credentials. | Needs Review | Deploy role trust policy pinning to refs/heads/main is asserted but not implemented in any artifact |
| RP-01.02 — Only commits whose checks passed on both the pull request and main MUST be deployed. | Failed | OnlyCheckedCommitsDeployed does not hold in the design (spec/Pipeline.cfg); OnlyCheckedCommitsDeployed does not hold in the code (spec/DeployWorkflow.cfg); deploy runs with if: always(), so the checks gate can be bypassed; workflow_dispatch skips checks and deploys an unchecked commit; Deploy job runs even when main checks fail or are skipped (if: always()); workflow_dispatch hotfix path deploys without main checks; deploy runs regardless of checks result (if: always()); workflow_dispatch deploys with checks skipped, from any ref |
| RP-02.01 — Every out-of-band change to production MUST be tracked in an Issue until it is remediated. | Failed | Scheduled drift check is not implemented (DriftCheckEnabled assumption unmet); Drift Issue closure is not gated on a recheck (CloseRequiresRecheck assumption unmet) |
| RP-03.01 — Production storage MUST be encrypted at rest with a customer-managed key. | Needs Review | static configuration value (KMS CMK on storage); no state transition |

## Findings

### [error] workflow_dispatch deploys with checks skipped, from any ref

`impl/nonconformance` · `1fb911ab8513b390` · requirements: RP-01.02 · threats: T6

checks is limited to push events (line 10), but the workflow also triggers on workflow_dispatch (line 5). On dispatch checks is skipped, and if: always() lets deploy run anyway on whatever branch/ref the dispatcher selects, so unchecked (and non-main) commits get deployed. Fix: remove workflow_dispatch or run checks on it as well, require needs.checks.result == 'success', and restrict to github.ref == 'refs/heads/main' (plus an environment protection rule / OIDC sub condition on the role).

Location: `release-pipeline/ci/deploy.yml:5`

### [error] deploy runs with if: always(), so the checks gate can be bypassed

`impl/nonconformance` · `618606e1044030dc` · requirements: RP-01.02 · threats: T2

The deploy job has needs: [checks] but if: always(). always() makes deploy run regardless of the result of checks (success, failure, skipped or cancelled). So deploy is not limited to commits in mainPass. On push, a commit whose `make test` failed is still deployed with the production role.

Location: `release-pipeline/ci/deploy.yml:17`

### [error] Scheduled drift check is not implemented (DriftCheckEnabled assumption unmet)

`impl/nonconformance` · `80afb644df320bae` · requirements: RP-02.01 · threats: T4

docs/design.md:6 says a scheduled drift check compares production with the last applied state and opens an Issue. The only workflow, ci/deploy.yml, triggers only on push to main and workflow_dispatch (lines 2-5). It has no schedule trigger, no drift-comparison step and no Issue-creation step, and no other workflow exists in the example. An out-of-band change (the spec's OutOfBand action) therefore never leads to DriftCheck, issueOpen never becomes TRUE, and DriftTracked (drift ~> issueOpen) fails. This is the NoDriftCheck.cfg counterexample.

Location: `release-pipeline/ci/deploy.yml:2`

### [error] Deploy job runs even when main checks fail or are skipped (if: always())

`impl/nonconformance` · `97c10b41c53a72f9` · requirements: RP-01.02 · threats: T3

In ci/deploy.yml the deploy job has `needs: [checks]` with `if: always()`. GitHub Actions therefore runs deploy whether checks succeeded, failed, was cancelled or was skipped. On a push to main, a commit whose `make test` fails is still deployed with the OIDC deploy role. This breaks the spec's PushDeploy assumption that deploy happens only when checks pass (mainPass). Fix: use `if: needs.checks.result == 'success'`, or drop `always()`.

Location: `release-pipeline/ci/deploy.yml:17`

### [error] Drift Issue closure is not gated on a recheck (CloseRequiresRecheck assumption unmet)

`impl/nonconformance` · `c5ab908524584bd4` · requirements: RP-02.01 · threats: T4

docs/design.md:11 says the Issue closes when a recheck matches, but no artifact enforces this. There is no automation that closes the Issue only after a clean recheck, and no control that stops the Issue being closed manually or by other automation while drift persists. GitHub Issues can be closed by anyone with triage or write access. The spec's CloseIssue guard (CloseRequiresRecheck => ~drift) is therefore not provided: an Issue can close while drift = TRUE, which violates DriftIssueNotClosedEarly (the EarlyClose.cfg counterexample). The change then persists untracked, because nothing reopens the Issue: DriftCheck fires only on a fresh detection, and no scheduled check exists.

Location: `release-pipeline/docs/design.md:11`

### [error] deploy runs regardless of checks result (if: always())

`impl/nonconformance` · `e0069f9d4e49576f` · requirements: RP-01.02 · threats: T6

jobs.deploy has needs: [checks] with if: always(). always() overrides the default success() condition, so on push to main when 'make test' fails (or checks is cancelled), deploy still assumes arn:aws:iam::123456789012:role/deploy via OIDC and runs 'make deploy', shipping a failing commit. Violates RP-01.02. Fix: drop the if or use if: needs.checks.result == 'success'.

Location: `release-pipeline/ci/deploy.yml:17`

### [error] workflow_dispatch hotfix path deploys without main checks

`impl/nonconformance` · `e39644754da1d466` · requirements: RP-01.02 · threats: T3

deploy.yml is triggered by workflow_dispatch (line 5). The checks job is gated on `github.event_name == 'push'` (line 10), so a manual run skips it, and `if: always()` lets deploy run anyway. Main's tip is deployed with no checks on main. Nothing ties the dispatched commit to a PR whose checks passed either. design.md step 5 states the hotfix run skips checks on purpose. This is the DispatchDeploy action with DispatchSkipsChecks = TRUE, which violates OnlyCheckedCommitsDeployed (RP-01.02).

Location: `release-pipeline/ci/deploy.yml:5`

### [error] workflow_dispatch skips checks and deploys an unchecked commit

`impl/nonconformance` · `f96eb1b876b4ca82` · requirements: RP-01.02 · threats: T2

workflow_dispatch (line 5) is enabled and checks has if: github.event_name == 'push' (line 10), so a manual run skips checks. deploy then runs (line 17) and assumes arn:aws:iam::...:role/deploy. A maintainer, or a compromised maintainer account, can deploy any ref they choose without the main checks. This violates RP-01.02. design.md section 5 ('The manual run skips the checks') states this behaviour openly, which contradicts the requirement.

Location: `release-pipeline/ci/deploy.yml:10`

### [error] OnlyCheckedCommitsDeployed does not hold in the design (spec/Pipeline.cfg)

`spec/property-violated` · `04e775d0254ce21f` · requirements: RP-01.02 · threats: T2, T3, T6

TLC found a 5-step behaviour of spec/Pipeline.tla that violates OnlyCheckedCommitsDeployed. The design therefore cannot satisfy: RP-01.02: Only commits whose checks passed on both the pull request and main MUST be deployed. Steps: Initial predicate → PrChecksPass → OutOfBand → Merge → DispatchDeploy.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    closedEarly = FALSE
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPass = {}
    merged = {}
    prCred = FALSE
    prPass = {}
2: PrChecksPass line 11, col 20 to line 12, col 87 of module Pipeline
    closedEarly = FALSE
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPass = {}
    merged = {}
    prCred = FALSE
    prPass = {c1}
3: OutOfBand line 27, col 14 to line 28, col 88 of module Pipeline
    closedEarly = FALSE
    deployed = {}
    drift = TRUE
    issueOpen = FALSE
    mainPass = {}
    merged = {}
    prCred = FALSE
    prPass = {c1}
4: Merge line 16, col 13 to line 18, col 87 of module Pipeline
    closedEarly = FALSE
    deployed = {}
    drift = TRUE
    issueOpen = FALSE
    mainPass = {}
    merged = {c1}
    prCred = FALSE
    prPass = {c1}
5: DispatchDeploy line 23, col 22 to line 26, col 75 of module Pipeline
    closedEarly = FALSE
    deployed = {c1}
    drift = TRUE
    issueOpen = FALSE
    mainPass = {}
    merged = {c1}
    prCred = FALSE
    prPass = {c1}
```

</details>

### [error] OnlyCheckedCommitsDeployed does not hold in the code (spec/DeployWorkflow.cfg)

`spec/property-violated` · `4d9edd3e3fd1df8b` · requirements: RP-01.02 · threats: T2, T3, T6

TLC found a 2-step behaviour of spec/DeployWorkflow.tla that violates OnlyCheckedCommitsDeployed. The design therefore cannot satisfy: RP-01.02: Only commits whose checks passed on both the pull request and main MUST be deployed. Steps: Initial predicate → Push.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    checked = {}
    deployed = {}
    prCred = FALSE
2: Push line 21, col 3 to line 24, col 21 of module DeployWorkflow
    checked = {}
    deployed = {c1}
    prCred = FALSE
```

</details>

### [warning] Main ruleset requiring PR checks is not present as code

`impl/nonconformance` · `12c422e11c687bfb` · requirements: RP-01.02 · threats: T3

The guard RulesetRequiresChecks (Merge requires prPass) is asserted only in docs/design.md line 2. The repo has no ruleset or branch-protection configuration (Terraform, ruleset JSON) that requires status checks or blocks bypass actors and direct pushes. The guard cannot be verified and may be missing or bypassable. If it is absent, a direct push to main reaches the push-triggered deploy without PR checks.

Location: `release-pipeline/docs/design.md:2`

### [warning] Deploy role trust policy pinning to refs/heads/main is asserted but not implemented in any artifact

`impl/nonconformance` · `35d9833aa7baf488` · requirements: RP-01.01 · threats: T1

deploy.yml assumes arn:aws:iam::123456789012:role/deploy through GitHub OIDC (role-to-assume). The only defence against a PR job that adds 'permissions: id-token: write' and the same configure-aws-credentials step is the role's trust-policy condition on token.actions.githubusercontent.com:sub = repo:<org>/<repo>:ref:refs/heads/main. No trust policy or IaC exists in the repository, and design.md line 7 only states it. If the condition is a wildcard (repo:<org>/<repo>:*), StringLike on the repo, or aud-only, a pull_request run gets a token with sub repo:<org>/<repo>:pull_request and assumes the production role. That violates RP-01.01. The spec constant RoleTrustsMainOnly = TRUE is unverified. Fix: commit the trust policy as IaC with StringEquals on sub = ref:refs/heads/main, or with an environment-scoped sub plus an environment protection rule, and add a policy test.

Location: `release-pipeline/ci/deploy.yml:26`

### [note] PrRequestsIdToken is attacker-controlled and cannot serve as a guard

`impl/nonconformance` · `0345b9e96c21b267` · requirements: RP-01.01 · threats: T1

design.md line 7 says 'Pull request jobs do not request id-token: write'. In a same-repo PR, the workflow file and its permissions block come from the PR head, so the PR author chooses them. This is the exact edit the threat describes. Forks get a read-only token without id-token, but same-repo branches do not have that restriction. The spec's PrRequestsIdToken = FALSE assumption therefore does not hold against the threat actor, and RP-01.01 depends entirely on the unverified trust policy (finding 1).

Location: `release-pipeline/docs/design.md:7`

### [note] RP-03.01 is not backed by a behavioural property

`trace/requirement-without-property` · `65697aa470bfd6b3` · requirements: RP-03.01

Reason given: static configuration value (KMS CMK on storage); no state transition. The requirement needs evidence outside the model.

## Threats

| Threat | Severity | STRIDE | Properties |
|---|---|---|---|
| T1 — A pull request's job assumes the deploy role | critical | Elevation of privilege | NoWriteCredentialOnPullRequest |
| T2 — Manual dispatch deploys an unchecked commit | high | Tampering, Elevation of privilege | OnlyCheckedCommitsDeployed |
| T3 — Merge without passing PR checks | high | Tampering | OnlyCheckedCommitsDeployed |
| T4 — Out-of-band change goes untracked | medium | Tampering, Repudiation | DriftTracked, DriftIssueNotClosedEarly |
| T5 — Production data stored without a customer-managed key | medium | Information disclosure |  |
| T6 — Push to main deploys a commit whose checks failed | high | Tampering | OnlyCheckedCommitsDeployed |

## Frameworks

| Framework | Addressed | Passed | Failed | Needs Review | Not Addressed criteria |
|---|---|---|---|---|---|
| FedRAMP | 0/12 | 0 | 0 | 0 | AC, AU, CA, CM, CP, IA, IR, RA, SA, SC, SI, SR |
| ISO42001 | 0/9 | 0 | 0 | 0 | A.2, A.3, A.4, A.5, A.6, A.7, A.8, A.9, A.10 |
| METI-SMS | 0/10 | 0 | 0 | 0 | II.2.7, II.5.1, II.5.2, II.5.3, II.5.4, II.5.5, II.5.7, II.5.8, II.8, II.9 |
| NIST-800-207 | 0/7 | 0 | 0 | 0 | T1, T2, T3, T4, T5, T6, T7 |
| SCS | 0/8 | 0 | 0 | 0 | GOV, SUP, AST, ACC, VUL, MON, INC, REC |
| SLSA | 0/4 | 0 | 0 | 0 | Build-L1, Build-L2, Build-L3, Verify |
| SOC2 | 3/22 | 0 | 2 | 1 | CC1, CC2, CC3, CC4, CC5, CC6.2, CC6.3, CC6.6, CC6.7, CC6.8, CC7.2, CC7.3, CC7.4, CC7.5, CC9.1, CC9.2, A1, C1, PI1 |
