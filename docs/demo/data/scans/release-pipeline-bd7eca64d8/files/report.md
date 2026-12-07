# Parsentry report: release-pipeline

GitHub Actions pipeline that checks pull requests, re-checks pushes to main and deploys main's tip to AWS via an OIDC-assumed deploy role; a hotfix workflow_dispatch path and a scheduled drift check complete the design. Trust boundaries are PR author → CI, CI → AWS OIDC role, and out-of-band console changes → production.

**Evaluation: Failed** — 4 requirements: 0 Passed, 3 Failed, 1 Needs Review, 0 Not Run

## Requirements

| Requirement | Result | Why |
|---|---|---|
| RP-01.01 — A pull request's job MUST NOT obtain production deploy credentials. | Failed | Deploy job requests OIDC credentials on any dispatched ref |
| RP-01.02 — Only commits whose checks passed on both the pull request and main MUST be deployed. | Failed | OnlyCheckedCommitsDeployed does not hold in the design (spec/Pipeline.cfg); OnlyCheckedCommitsDeployed does not hold in the code (spec/DeployWorkflow.cfg); OnlyCheckedCommitsDeployed does not hold in the code (spec/Fixed.cfg); Manual workflow_dispatch deploys without main checks; Deploy runs even when push checks fail; deploy runs after failed checks due to if: always(); workflow_dispatch deploys without running checks |
| RP-02.01 — Every out-of-band change to production MUST be tracked in an Issue until it is remediated. | Failed | Scheduled drift check promised by design is not implemented |
| RP-03.01 — Production storage MUST be encrypted at rest with a customer-managed key. | Needs Review | static configuration value (storage encryption key); no state transition, and no IaC in corpus |

## Findings

### [error] deploy runs after failed checks due to if: always()

`impl/nonconformance` · `62b2d5db0371fdb4` · requirements: RP-01.02 · threats: T2

deploy.yml:17 if: always() overrides the success() gate implied by needs: [checks] (line 16). A push to main whose make test fails still executes make deploy. Fix: if: needs.checks.result == 'success'.

Location: `release-pipeline/ci/deploy.yml:17`

### [error] workflow_dispatch deploys without running checks

`impl/nonconformance` · `6318912129092f53` · requirements: RP-01.02 · threats: T2

deploy.yml:5 allows workflow_dispatch; checks is skipped for non-push events (line 10), and deploy (if: always(), line 17) proceeds, deploying any dispatched ref with no checks on main.

Location: `release-pipeline/ci/deploy.yml:10`

### [error] Deploy job requests OIDC credentials on any dispatched ref

`impl/nonconformance` · `d1bfd6cbcbae3481` · requirements: RP-01.01 · threats: T3

deploy.yml:5 declares workflow_dispatch with no branch restriction. The deploy job (if: always(), line 17) has id-token: write (line 20) and assumes role/deploy (line 24-26) without checking github.ref == 'refs/heads/main' and without a protected environment. A user with write access can dispatch the workflow on a feature branch and request production credentials. Only the IAM trust policy could block this, and that policy is not in the corpus.

Location: `release-pipeline/ci/deploy.yml:20`

### [error] Deploy runs even when push checks fail

`impl/nonconformance` · `d204ef17e7defa74` · requirements: RP-01.02 · threats: T1

`if: always()` overrides the implicit success() dependency on needs: [checks], so a push to main whose `make test` fails or is cancelled is still deployed.

Location: `release-pipeline/ci/deploy.yml:17`

### [error] Scheduled drift check promised by design is not implemented

`impl/nonconformance` · `e403f71ce9ae38b6` · requirements: RP-02.01 · threats: T4

design.md:10 promises a scheduled drift check that opens an Issue and closes it on a matching recheck. The only workflow, ci/deploy.yml (on: push/workflow_dispatch, lines 2-5), has no schedule trigger and no drift or Issue step, so an out-of-band console change to production is never detected or tracked (RP-02.01, DriftTrackedUntilRemediated).

Location: `release-pipeline/ci/deploy.yml:2`

### [error] Manual workflow_dispatch deploys without main checks

`impl/nonconformance` · `f35daf2b94b80b7b` · requirements: RP-01.02 · threats: T1

workflow_dispatch (line 5) skips the checks job (if: github.event_name == 'push', line 10); deploy's `if: always()` (line 17) runs anyway and assumes the deploy role, shipping unchecked main tip. Violates RP-01.02.

Location: `release-pipeline/ci/deploy.yml:17`

### [error] OnlyCheckedCommitsDeployed does not hold in the design (spec/Pipeline.cfg)

`spec/property-violated` · `04e775d0254ce21f` · requirements: RP-01.02 · threats: T1, T2

TLC found a 5-step behaviour of spec/Pipeline.tla that violates OnlyCheckedCommitsDeployed. It therefore cannot satisfy: RP-01.02: Only commits whose checks passed on both the pull request and main MUST be deployed. Steps: Initial predicate → Drift → PRCheck → Merge → Hotfix.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    merged = {}
    prCred = FALSE
    prPassed = (c1 :> FALSE @@ c2 :> FALSE)
2: Drift line 24, col 10 to line 24, col 110 of module Pipeline
    deployed = {}
    drift = TRUE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    merged = {}
    prCred = FALSE
    prPassed = (c1 :> FALSE @@ c2 :> FALSE)
3: PRCheck line 11, col 15 to line 12, col 85 of module Pipeline
    deployed = {}
    drift = TRUE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    merged = {}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
4: Merge line 15, col 13 to line 17, col 85 of module Pipeline
    deployed = {}
    drift = TRUE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    merged = {c1}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
5: Hotfix line 22, col 14 to line 23, col 84 of module Pipeline
    deployed = {c1}
    drift = TRUE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    merged = {c1}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
```

</details>

### [error] OnlyCheckedCommitsDeployed does not hold in the code (spec/DeployWorkflow.cfg)

`spec/property-violated` · `4d9edd3e3fd1df8b` · requirements: RP-01.02 · threats: T1, T2

TLC found a 4-step behaviour of spec/DeployWorkflow.tla that violates OnlyCheckedCommitsDeployed. It therefore cannot satisfy: RP-01.02: Only commits whose checks passed on both the pull request and main MUST be deployed. Steps: Initial predicate → PRCheck → Merge → Push.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    credRefs = {}
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {}
    prCred = FALSE
    prPassed = (c1 :> FALSE @@ c2 :> FALSE)
2: PRCheck line 15, col 15 to line 16, col 95 of module DeployWorkflow
    credRefs = {}
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
3: Merge line 17, col 13 to line 18, col 95 of module DeployWorkflow
    credRefs = {}
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {c1}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
4: Push line 20, col 12 to line 25, col 70 of module DeployWorkflow
    credRefs = {"main"}
    deployed = {c1}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {c1}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
```

</details>

### [error] OnlyCheckedCommitsDeployed does not hold in the code (spec/Fixed.cfg)

`spec/property-violated` · `9ec815fbe1156339` · requirements: RP-01.02 · threats: T1, T2

TLC found a 5-step behaviour of spec/DeployWorkflow.tla that violates OnlyCheckedCommitsDeployed. It therefore cannot satisfy: RP-01.02: Only commits whose checks passed on both the pull request and main MUST be deployed. Steps: Initial predicate → PRCheck → Merge → Push → Push.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    credRefs = {}
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {}
    prCred = FALSE
    prPassed = (c1 :> FALSE @@ c2 :> FALSE)
2: PRCheck line 15, col 15 to line 16, col 95 of module DeployWorkflow
    credRefs = {}
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
3: Merge line 17, col 13 to line 18, col 95 of module DeployWorkflow
    credRefs = {}
    deployed = {}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {c1}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
4: Push line 20, col 12 to line 25, col 70 of module DeployWorkflow
    credRefs = {"main"}
    deployed = {c1}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> TRUE @@ c2 :> FALSE)
    onMain = {c1}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
5: Push line 20, col 12 to line 25, col 70 of module DeployWorkflow
    credRefs = {"main"}
    deployed = {c1}
    drift = FALSE
    issueOpen = FALSE
    mainPassed = (c1 :> FALSE @@ c2 :> FALSE)
    onMain = {c1}
    prCred = FALSE
    prPassed = (c1 :> TRUE @@ c2 :> FALSE)
```

</details>

### [warning] Design documents a check-skipping hotfix path

`impl/nonconformance` · `05375480ded4683a` · requirements: RP-01.02 · threats: T1

The design explicitly allows manual deploys that skip checks, so the bypass is intended rather than accidental; RP-01.02 cannot hold without removing it or requiring checks in the dispatch path.

Location: `release-pipeline/docs/design.md:8`

### [warning] Trust policy restricting sub to refs/heads/main is asserted but not present

`impl/nonconformance` · `70973e19b8b17221` · requirements: RP-01.01 · threats: T3

design.md:7 states that the deploy role trusts only refs/heads/main. The spec relies on this guard, but no IaC or policy artifact implements it, so conformance cannot be shown. If the trust policy uses a wildcard sub (for example repo:org/repo:*), any branch, and pull_request runs that request id-token, can assume the deploy role.

Location: `release-pipeline/docs/design.md:7`

### [note] RP-03.01 is not backed by a behavioural property

`trace/requirement-without-property` · `65697aa470bfd6b3` · requirements: RP-03.01

Reason given: static configuration value (storage encryption key); no state transition, and no IaC in corpus. The requirement needs evidence outside the model.

## Threats

| Threat | Severity | STRIDE | Properties |
|---|---|---|---|
| T1 — Hotfix workflow_dispatch deploys unchecked commits | high | Tampering, Elevation of privilege | OnlyCheckedCommitsDeployed |
| T2 — Push deploy proceeds after failed main checks | high | Tampering | OnlyCheckedCommitsDeployed |
| T3 — Non-main ref obtains deploy credentials | critical | Elevation of privilege, Spoofing | NoDeployCredentialOnPullRequest |
| T4 — Out-of-band production change goes untracked | medium | Tampering, Repudiation | DriftTrackedUntilRemediated |
| T5 — Production data stored without customer-managed key | medium | Information disclosure |  |
