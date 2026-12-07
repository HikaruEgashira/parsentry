# Parsentry report: example change control

Changes are approved by someone other than their author, tested and deployed. An emergency path deploys an approved change before its tests have run.

**Evaluation: Failed** — 4 requirements: 1 Passed, 3 Failed, 0 Needs Review, 0 Not Run

## Requirements

| Requirement | Result | Why |
|---|---|---|
| CC-01.01 — A change MUST be approved by someone other than its author before it is deployed. | Passed | IndependentlyApproved holds in every reachable state |
| CC-01.02 — Every deployed change MUST have passed its tests. | Failed | DeployedChangesTested does not hold in the design (spec/Emergency.cfg); production — CC-01.02: Every deployed change MUST have passed its tests; Deploy / EmergencyDeploy — CC-01.02: Every deployed change MUST have passed its tests; Approve(c, p) — CC-01.02: Every deployed change MUST have passed its tests |
| CC-02.01 — Production storage MUST be encrypted at rest. | Failed | EncryptedAtRest does not hold in the code (spec/Storage.cfg); No guard forces KMS on every write; SSE default can drift or lag |
| CC-02.02 — Access to production data MUST be reviewed every quarter. | Failed | No guard forces KMS on every write; SSE default can drift or lag |

## Findings

### [error] Approve(c, p) — CC-01.02: Every deployed change MUST have passed its tests

`asset/violation` · `04c0fb15c2e2354c` · requirements: CC-01.02

Approval alone is sufficient for EmergencyDeploy; approval does not require prior testing, so an approved change deploys untested.

Location: `change-control/model/spec/ChangeControl.tla:54`

### [error] Deploy / EmergencyDeploy — CC-01.02: Every deployed change MUST have passed its tests

`asset/violation` · `0d01c32e383bf189` · requirements: CC-01.02

EmergencyDeploy deploys without c \in tested, enabled by AllowEmergency = TRUE in ChangeControl.cfg and Emergency.cfg; an untested change reaches production (threat T2).

Location: `change-control/model/spec/ChangeControl.tla:52`

### [error] production — CC-01.02: Every deployed change MUST have passed its tests

`asset/violation` · `7f905a948c66e2a6` · requirements: CC-01.02

EmergencyDeploy adds an approved change to deployed without requiring c \in tested; the design config Emergency.cfg sets AllowEmergency = TRUE, so DeployedChangesTested is violated (the model's expect: pass is wrong).

Location: `change-control/model/spec/ChangeControl.tla:52`

### [error] No guard forces KMS on every write; SSE default can drift or lag

`impl/nonconformance` · `cbc265f4211ebf77` · requirements: CC-02.01, CC-02.02 · threats: T3

aws_s3_bucket.data (storage.tf:3) is created before aws_s3_bucket_server_side_encryption_configuration.data (storage.tf:7) applies, and the SSE rule can later be changed out of band. No aws_s3_bucket_policy denies s3:PutObject when s3:x-amz-server-side-encryption != aws:kms, so objects written in either window are stored with a non-KMS default (e.g. SSE-S3). This is the spec's Put without the DriftDetected precondition, which TLC shows violates EncryptedAtRest.

Location: `change-control/infra/storage.tf:7`

### [error] EncryptedAtRest does not hold in the code (spec/Storage.cfg)

`spec/property-violated` · `65891097204238f9` · requirements: CC-02.01 · threats: T3

TLC found a 3-step behaviour of spec/Storage.tla that violates EncryptedAtRest. It therefore cannot satisfy: CC-02.01: Production storage MUST be encrypted at rest. Steps: Initial predicate → ApplyBucket → Put.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    bucket = FALSE
    sse = "none"
    stored = (o1 :> "absent" @@ o2 :> "absent")
2: ApplyBucket line 10, col 16 to line 10, col 69 of module Storage
    bucket = TRUE
    sse = "none"
    stored = (o1 :> "absent" @@ o2 :> "absent")
3: Put line 16, col 11 to line 17, col 78 of module Storage
    bucket = TRUE
    sse = "none"
    stored = (o1 :> "none" @@ o2 :> "absent")
```

</details>

### [error] DeployedChangesTested does not hold in the design (spec/Emergency.cfg)

`spec/property-violated` · `99d9c4a00c0513e4` · requirements: CC-01.02 · threats: T2

TLC found a 3-step behaviour of spec/ChangeControl.tla that violates DeployedChangesTested. It therefore cannot satisfy: CC-01.02: Every deployed change MUST have passed its tests. Steps: Initial predicate → Approve → EmergencyDeploy.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    approver = (c1 :> NoOne @@ c2 :> NoOne)
    author = (c1 :> bob @@ c2 :> alice)
    deployed = {}
    tested = {}
2: Approve line 22, col 5 to line 25, col 45 of module ChangeControl
    approver = (c1 :> alice @@ c2 :> NoOne)
    author = (c1 :> bob @@ c2 :> alice)
    deployed = {}
    tested = {}
3: EmergencyDeploy line 39, col 5 to line 42, col 45 of module ChangeControl
    approver = (c1 :> alice @@ c2 :> NoOne)
    author = (c1 :> bob @@ c2 :> alice)
    deployed = {c1}
    tested = {}
```

</details>

### [warning] Encryption test checks the plan only; post-apply drift is undetected

`impl/nonconformance` · `42324df2ad00b199` · requirements: CC-02.01, CC-02.02 · threats: T3

storage.tftest.hcl:17 uses `command = plan` and asserts the configured sse_algorithm, not the deployed bucket state. No refresh-only plan, AWS Config rule, or scheduled check exists, so DriftDetected is FALSE in practice.

Location: `change-control/infra/tests/storage.tftest.hcl:17`

### [note] example-production-data — CC-02.02: Access to production data MUST be reviewed every quarter

`asset/unverified` · `383769636c3fac93` · requirements: CC-02.02

No bucket policy, IAM, or access-review process is defined in the inputs.

Location: `change-control/infra/storage.tf:3`

### [note] example-production-data — CC-01.02: Every deployed change MUST have passed its tests

`asset/unverified` · `5f7a648efbc2b39c` · requirements: CC-01.02

infra/tests/storage.tftest.hcl exists, but nothing shows tests gate the apply of this bucket.

Location: `change-control/infra/storage.tf:3`

### [note] aws_s3_bucket_server_side_encryption_configuration.data — CC-01.01: A change MUST be approved by someone other than its author before it is deployed

`asset/unverified` · `d5609c2e58d5cf55` · requirements: CC-01.01

No approval gate for applying this Terraform resource is present.

Location: `change-control/infra/storage.tf:7`

### [note] example-production-data — CC-01.01: A change MUST be approved by someone other than its author before it is deployed

`asset/unverified` · `ddb7c4b73abe4553` · requirements: CC-01.01

No pipeline or approval gate for applying storage.tf is present in the inputs.

Location: `change-control/infra/storage.tf:3`

### [note] aws_s3_bucket_server_side_encryption_configuration.data — CC-01.02: Every deployed change MUST have passed its tests

`asset/unverified` · `e4b6ad43b863724d` · requirements: CC-01.02

A tftest file exists but nothing shows it gates deployment.

Location: `change-control/infra/storage.tf:7`

### [note] SSE uses the AWS-managed key, not a dedicated service key

`impl/nonconformance` · `1d58718111791c60` · requirements: CC-02.01, CC-02.02 · threats: T3

storage.tf:11 sets sse_algorithm = aws:kms without kms_master_key_id, so the aws/s3 managed key is used; any principal with s3:GetObject in the account can decrypt, and key access cannot be scoped to the service.

Location: `change-control/infra/storage.tf:11`

### [note] CC-02.02 is not backed by a behavioural property

`trace/requirement-without-property` · `8a86989702c6d58f` · requirements: CC-02.02

Reason given: A periodic human review of access; not a state transition of the deployed code. The requirement needs evidence outside the model.

## Threats

| Threat | Severity | STRIDE | Properties |
|---|---|---|---|
| T1 — A self-approved change reaches production | high | Elevation of privilege | IndependentlyApproved |
| T2 — An untested change reaches production | high | Tampering | DeployedChangesTested |
| T3 — Production data read without the service key | medium | Information disclosure | EncryptedAtRest |

## Assets

| Asset | Kind | Personal data | Result | Violations |
|---|---|---|---|---|
| production | service | — | Failed | CC-01.02 |
| example-production-data | bucket | — | Needs Review |  |
| aws_s3_bucket_server_side_encryption_configuration.data | other | — | Needs Review |  |
| Deploy / EmergencyDeploy | job | identity | Failed | CC-01.02 |
| Approve(c, p) | other | identity | Failed | CC-01.02 |
