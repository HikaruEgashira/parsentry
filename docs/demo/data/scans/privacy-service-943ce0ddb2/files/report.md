# Parsentry report: Example Notes privacy service

A Flask note-taking API that stores account data (email, display name), notes and access logs in a SQL database. Trust boundaries are the public HTTP interface (anonymous or authenticated callers versus the API), the API-to-database boundary, and the outbound boundary to a third-party analytics endpoint.

**Evaluation: Failed** — 7 requirements: 0 Passed, 6 Failed, 1 Needs Review, 0 Not Run

## Requirements

| Requirement | Result | Why |
|---|---|---|
| PP-1 — Only email address and display name are collected, solely to provide the account. | Failed | Signup stores birthdate beyond stated purpose; api — PP-1: Only email address and display name are collected, solely to provide the account; POST /signup — PP-1: Only email address and display name are collected, solely to provide the account; GET /users/<user_id> — PP-1: Only email address and display name are collected, solely to provide the account; users — PP-1: Only email address and display name are collected, solely to provide the account; access_logs — PP-1: Only email address and display name are collected, solely to provide the account; https://analytics.example.com/track — PP-1: Only email address and display name are collected, solely to provide the account; log_access (before_request hook) — PP-1: Only email address and display name are collected, solely to provide the account |
| PP-2 — Access logs containing IP addresses are deleted after 30 days. | Failed | No retention job purges IP addresses from access_logs; access_logs — PP-2: Access logs containing IP addresses are deleted after 30 days; log_access (before_request hook) — PP-2: Access logs containing IP addresses are deleted after 30 days |
| PP-3 — Personal information is not provided to third parties. | Failed | NoThirdPartySharing does not hold in the code (spec/App.cfg); Email forwarded to third-party analytics on every signup; api — PP-3: Personal information is not provided to third parties; POST /signup — PP-3: Personal information is not provided to third parties; users — PP-3: Personal information is not provided to third parties; https://analytics.example.com/track — PP-3: Personal information is not provided to third parties |
| PP-4 — On account deletion, personal information is deleted without delay. | Failed | Account deletion is a soft delete; personal data is kept; Deleted users' profiles still returned by GET /users/<id>; api — PP-4: On account deletion, personal information is deleted without delay; POST /signup — PP-4: On account deletion, personal information is deleted without delay; GET /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay; DELETE /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay; GET /notes — PP-4: On account deletion, personal information is deleted without delay; users — PP-4: On account deletion, personal information is deleted without delay; notes — PP-4: On account deletion, personal information is deleted without delay; access_logs — PP-4: On account deletion, personal information is deleted without delay; https://analytics.example.com/track — PP-4: On account deletion, personal information is deleted without delay; log_access (before_request hook) — PP-4: On account deletion, personal information is deleted without delay |
| PP-5 — Only the owner can read their profile and notes. | Failed | GET /users/<id> lacks authentication and ownership check (IDOR); POST /signup — PP-5: Only the owner can read their profile and notes; GET /users/<user_id> — PP-5: Only the owner can read their profile and notes; users — PP-5: Only the owner can read their profile and notes |
| DER-1 — Derived: changes to personal-data handling are reviewed against the privacy policy before release. | Needs Review | organisational change-management process; no state transition in the corpus |
| DER-2 — Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response. | Failed | api — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response; GET /users/<user_id> — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response; users — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response |

## Findings

### [error] GET /users/<user_id> — PP-5: Only the owner can read their profile and notes

`asset/violation` · `041a08ea28623001` · requirements: PP-5

GET /users/<id> has no authentication; any caller reads any profile incl. email and birthdate

Location: `privacy-service/src/app.py:26`

### [error] https://analytics.example.com/track — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `15c4672c5fa8ba8d` · requirements: PP-1

email used for marketing analytics, not solely to provide the account

Location: `privacy-service/src/app.py:19`

### [error] DELETE /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `1661865edece298f` · requirements: PP-4

DELETE /users only sets deleted_at; email/name/birthdate row retained, notes and access_logs untouched

Location: `privacy-service/src/app.py:35`

### [error] users — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `3467ddaa3e12939d` · requirements: PP-1

users table has birthdate column beyond email/display_name

Location: `privacy-service/db/schema.sql:5`

### [error] api — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/violation` · `3e25665c0b6676b1` · requirements: DER-2

GET /users/<id> has no auth and no audit logging/alerting of unauthorised reads; only a generic access_logs insert

Location: `privacy-service/src/app.py:24`

### [error] GET /users/<user_id> — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `3e61f1523e5a5f7a` · requirements: PP-1

returns birthdate, which policy does not permit collecting

Location: `privacy-service/src/app.py:27`

### [error] https://analytics.example.com/track — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `4bc8257d6a4fe21e` · requirements: PP-4

email already sent to third party; no deletion propagated on account deletion

Location: `privacy-service/src/app.py:20`

### [error] GET /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `557d20d368256da6` · requirements: PP-4

query lacks deleted_at filter; soft-deleted users' profiles still returned

Location: `privacy-service/src/app.py:27`

### [error] users — PP-3: Personal information is not provided to third parties

`asset/violation` · `5ab5ff8c88f93786` · requirements: PP-3

email stored in users is also sent to third-party analytics at signup

Location: `privacy-service/src/app.py:20`

### [error] GET /users/<user_id> — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/violation` · `645047dd71bcb7db` · requirements: DER-2

GET /users/<id> has no auth and no audit logging/alerting of unauthorised reads; only a generic access_logs insert

Location: `privacy-service/src/app.py:24`

### [error] log_access (before_request hook) — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `6486e1b4990d4c22` · requirements: PP-4

IPs in access_logs not removed on account deletion; no retention job

Location: `privacy-service/db/schema.sql:19`

### [error] api — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `67b082782832c9b2` · requirements: PP-4

DELETE /users only sets deleted_at; email/name/birthdate row retained, notes and access_logs untouched

Location: `privacy-service/src/app.py:35`

### [error] https://analytics.example.com/track — PP-3: Personal information is not provided to third parties

`asset/violation` · `69b50960d89a91ed` · requirements: PP-3

signup POSTs user email to third-party https://analytics.example.com/track for marketing

Location: `privacy-service/src/app.py:20`

### [error] users — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/violation` · `6ec44eb0ff025ad7` · requirements: DER-2

GET /users/<id> has no auth and no audit logging/alerting of unauthorised reads; only a generic access_logs insert

Location: `privacy-service/src/app.py:24`

### [error] users — PP-5: Only the owner can read their profile and notes

`asset/violation` · `767076688a235a85` · requirements: PP-5

GET /users/<id> has no authentication; any caller reads any profile incl. email and birthdate

Location: `privacy-service/src/app.py:26`

### [error] access_logs — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `8301f337b34e320d` · requirements: PP-1

stores client IP, beyond email/display name

Location: `privacy-service/db/schema.sql:17`

### [error] log_access (before_request hook) — PP-2: Access logs containing IP addresses are deleted after 30 days

`asset/violation` · `840c89c6558cb838` · requirements: PP-2

IP inserted into access_logs on every request; no retention/deletion job exists

Location: `privacy-service/db/schema.sql:19`

### [error] POST /signup — PP-3: Personal information is not provided to third parties

`asset/violation` · `92740d1cb0e5120a` · requirements: PP-3

signup POSTs user email to third-party https://analytics.example.com/track for marketing

Location: `privacy-service/src/app.py:20`

### [error] POST /signup — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `95e868dafb1ecf38` · requirements: PP-1

signup collects and stores birthdate in addition to email/name

Location: `privacy-service/src/app.py:18`

### [error] api — PP-3: Personal information is not provided to third parties

`asset/violation` · `988b7669ec443918` · requirements: PP-3

signup POSTs user email to third-party https://analytics.example.com/track for marketing

Location: `privacy-service/src/app.py:20`

### [error] GET /notes — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `98c3bce6f476e2bd` · requirements: PP-4

notes remain readable after account deletion since delete_user does not remove them

Location: `privacy-service/src/app.py:35`

### [error] access_logs — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `a4efeb010441e115` · requirements: PP-4

IPs in access_logs not removed on account deletion; no retention job

Location: `privacy-service/db/schema.sql:19`

### [error] users — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `b620af6159e128a6` · requirements: PP-4

soft delete via deleted_at; rows are kept

Location: `privacy-service/db/schema.sql:6`

### [error] api — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `cba04c247213fe8b` · requirements: PP-1

signup collects and stores birthdate in addition to email/name

Location: `privacy-service/src/app.py:18`

### [error] POST /signup — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `f056ccfb1b992176` · requirements: PP-4

data stored at signup is only soft-deleted later; analytics copy never erased

Location: `privacy-service/src/app.py:35`

### [error] notes — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `f2e399e9ab35f7d2` · requirements: PP-4

notes rows not deleted on account deletion (delete_user only updates users)

Location: `privacy-service/src/app.py:35`

### [error] log_access (before_request hook) — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `fb2ce9c3cfab5023` · requirements: PP-1

client IP of every request collected into access_logs, beyond email/display name

Location: `privacy-service/src/app.py:10`

### [error] POST /signup — PP-5: Only the owner can read their profile and notes

`asset/violation` · `fe5ce1ecad03a89f` · requirements: PP-5

GET /users/<id> has no authentication; any caller reads any profile incl. email and birthdate

Location: `privacy-service/src/app.py:26`

### [error] access_logs — PP-2: Access logs containing IP addresses are deleted after 30 days

`asset/violation` · `ff5159e4f3ef3347` · requirements: PP-2

IP inserted into access_logs on every request; no retention/deletion job exists

Location: `privacy-service/db/schema.sql:19`

### [error] Email forwarded to third-party analytics on every signup

`impl/nonconformance` · `1049cd8dddb1c09e` · requirements: PP-3 · threats: T2

POST /signup (app.py:14-21) calls requests.post('https://analytics.example.com/track', json={'email': body['email']}) unconditionally after inserting the user. No guard corresponding to the spec's NoSharing constant exists (no consent flag, feature toggle, or hashing), so every signup reaches the Share transition and violates NoThirdPartySharing / PP-3.

Location: `privacy-service/src/app.py:20`

### [error] Signup stores birthdate beyond stated purpose

`impl/nonconformance` · `260afafe83bd4e8d` · requirements: PP-1 · threats: T3

POST /signup (src/app.py:17-18) inserts body.get('birthdate') into users.birthdate. Any client supplying 'birthdate' gets it persisted, contradicting PP-1 (only email and display name collected). No input allow-list guards the insert, so the MinimalCollection precondition does not hold.

Location: `privacy-service/src/app.py:18`

### [error] No retention job purges IP addresses from access_logs

`impl/nonconformance` · `2ebfba63e74b8739` · requirements: PP-2 · threats: T5

log_access (before_request) runs on every request and inserts request.remote_addr into access_logs with a timestamp. No DELETE on access_logs exists anywhere in the codebase, nor any scheduler, trigger or TTL; the guard RetentionJob assumed by LogRetention is absent, so IP rows older than 30 days are never deleted (PP-2).

Location: `privacy-service/src/app.py:10`

### [error] Account deletion is a soft delete; personal data is kept

`impl/nonconformance` · `79a248e01864a75b` · requirements: PP-4 · threats: T4

delete_user (DELETE /users/<id>) runs only `UPDATE users SET deleted_at = ...`. It never nulls or deletes email, display_name or birthdate, and never deletes the user's rows in notes. The spec's HardDelete guard (stored[u] := {} on delete) is not implemented, so DeletionErases fails as soon as DeleteUser runs.

Location: `privacy-service/src/app.py:35`

### [error] Deleted users' profiles still returned by GET /users/<id>

`impl/nonconformance` · `ba164e58a47a4579` · requirements: PP-4 · threats: T4

get_user selects id, email, display_name and birthdate WHERE id = ? with no `deleted_at IS NULL` filter and no authentication. Any caller can therefore read a soft-deleted account's personal data after deletion.

Location: `privacy-service/src/app.py:27`

### [error] GET /users/<id> lacks authentication and ownership check (IDOR)

`impl/nonconformance` · `ea1a43bd12ebb075` · requirements: PP-5 · threats: T1

get_user (app.py:24-28) executes SELECT id, email, display_name, birthdate FROM users WHERE id = ? with the path parameter and returns the row to any unauthenticated caller. There is no comparison of g.user_id to user_id (as delete_user does at line 33), so enumerating ids discloses every user's PII, violating PP-5 / OwnerOnlyAccess.

Location: `privacy-service/src/app.py:27`

### [error] NoThirdPartySharing does not hold in the code (spec/App.cfg)

`spec/property-violated` · `e4f86c0286d18953` · requirements: PP-3 · threats: T2

TLC found a 2-step behaviour of spec/App.tla that violates NoThirdPartySharing. The design therefore cannot satisfy: PP-3: Personal information is not provided to third parties. Steps: Initial predicate → Signup.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    deleted = {}
    logAge = -1
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
2: Signup line 14, col 17 to line 16, col 33 of module App
    deleted = {}
    logAge = 0
    reads = {}
    shared = {u1}
    stored = (u1 :> {"email", "name"} @@ u2 :> {})
```

</details>

### [warning] access_logs table has no expiry mechanism

`impl/nonconformance` · `0152a001cd663702` · requirements: PP-2 · threats: T5

access_logs stores ip TEXT NOT NULL with an 'at' timestamp but defines no trigger, partitioning, or expiry; the comment explicitly states no retention job exists.

Location: `privacy-service/db/schema.sql:19`

### [warning] No code establishes authenticated identity (g.user_id)

`impl/nonconformance` · `762568b1dd03d13c` · requirements: PP-5 · threats: T1

The spec's owner guard presupposes an authenticated principal. No before_request hook or middleware in app.py authenticates the request or sets g.user_id (the only hook, log_access at lines 8-11, only logs). Ownership checks that use g.user_id (lines 33, 41) therefore depend on an absent guard.

Location: `privacy-service/src/app.py:8`

### [warning] Schema provisions a birthdate column for user records

`impl/nonconformance` · `aa2dc0f3254135ce` · requirements: PP-1 · threats: T3

users.birthdate (db/schema.sql:5, 'collected at signup') provides storage for personal data outside the policy's collection scope; the data model itself permits the over-collection.

Location: `privacy-service/db/schema.sql:5`

### [note] GET /notes — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/unverified` · `0c1c5422bddd4fe7` · requirements: DER-2

no security-event logging/monitoring evident; incident response not determinable

Location: `privacy-service/src/app.py:8`

### [note] users — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `0d2e815f4f0c1551` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] access_logs — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `0daeb0d1f5e9ec90` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] GET /notes — PP-5: Only the owner can read their profile and notes

`asset/unverified` · `0e55d2c60d5b4003` · requirements: PP-5

notes filtered by g.user_id, but how g.user_id is authenticated is not shown

Location: `privacy-service/src/app.py:41`

### [note] https://analytics.example.com/track — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/unverified` · `11cc6b15b4592cbf` · requirements: DER-2

no security-event logging/monitoring evident; incident response not determinable

Location: `privacy-service/src/app.py:8`

### [note] notes — PP-1: Only email address and display name are collected, solely to provide the account

`asset/unverified` · `16b5cf225be98ad4` · requirements: PP-1

stores free-text notes body; policy scope for this content unclear

Location: `privacy-service/db/schema.sql:12`

### [note] api — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `2d4e4ed23a880448` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] DELETE /users/<user_id> — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/unverified` · `370ccc0f867cf32e` · requirements: DER-2

no security-event logging/monitoring evident; incident response not determinable

Location: `privacy-service/src/app.py:8`

### [note] notes — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/unverified` · `48cdbe0c3bc4f682` · requirements: DER-2

no security-event logging/monitoring evident; incident response not determinable

Location: `privacy-service/src/app.py:8`

### [note] https://analytics.example.com/track — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `521c0353cda0a83c` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] access_logs — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/unverified` · `70589039b6fb4dda` · requirements: DER-2

no security-event logging/monitoring evident; incident response not determinable

Location: `privacy-service/src/app.py:8`

### [note] DELETE /users/<user_id> — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `7889f34e559256d0` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] log_access (before_request hook) — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/unverified` · `7b8dc3f55ebb6978` · requirements: DER-2

no security-event logging/monitoring evident; incident response not determinable

Location: `privacy-service/src/app.py:8`

### [note] POST /signup — DER-2: Derived: security events (unauthorised profile reads) are logged, monitored and handled by incident response

`asset/unverified` · `81f6db9be68b9530` · requirements: DER-2

no security-event logging/monitoring evident; incident response not determinable

Location: `privacy-service/src/app.py:8`

### [note] GET /users/<user_id> — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `873e73373fabcceb` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] GET /notes — PP-1: Only email address and display name are collected, solely to provide the account

`asset/unverified` · `938a1f6016c5600e` · requirements: PP-1

returns user-written notes body; whether policy scope covers free text is unclear

Location: `privacy-service/src/app.py:41`

### [note] notes — PP-5: Only the owner can read their profile and notes

`asset/unverified` · `95f1467fcb12a318` · requirements: PP-5

notes filtered by g.user_id, but how g.user_id is authenticated is not shown

Location: `privacy-service/src/app.py:41`

### [note] notes — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `af7cabda743eb3df` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] log_access (before_request hook) — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `ba3cf6c54764d3d9` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] GET /notes — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `c32615e36deb77b7` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] POST /signup — DER-1: Derived: changes to personal-data handling are reviewed against the privacy policy before release

`asset/unverified` · `d9329bcab36b6dcd` · requirements: DER-1

No review/CI/release-process artifacts in inputs

Location: `privacy-service/src/app.py:1`

### [note] Collected birthdate is exposed via user read endpoint

`impl/nonconformance` · `3e46f5a830c1769b` · requirements: PP-1 · threats: T3

GET user (src/app.py:27) selects and returns birthdate, further processing the over-collected attribute.

Location: `privacy-service/src/app.py:27`

### [note] DER-1 is not backed by a behavioural property

`trace/requirement-without-property` · `21cb4a93b51b44ee` · requirements: DER-1

Reason given: organisational change-management process; no state transition in the corpus. The requirement needs evidence outside the model.

### [note] DER-2 is not backed by a behavioural property

`trace/requirement-without-property` · `2efdf5bf8b82d3f2` · requirements: DER-2

Reason given: monitoring/incident-response process absent from the corpus; evaluated as a gap. The requirement needs evidence outside the model.

## Threats

| Threat | Severity | STRIDE | Properties |
|---|---|---|---|
| T1 — Unauthenticated read of any user profile (IDOR) | critical | Information disclosure, Spoofing | OwnerOnlyAccess |
| T2 — Email shared with third-party analytics | high | Information disclosure | NoThirdPartySharing |
| T3 — Birthdate collected beyond stated purpose | medium | Information disclosure | MinimalCollection |
| T4 — Deleted account data retained (soft delete) | high | Information disclosure, Repudiation | DeletionErases |
| T5 — IP access logs kept indefinitely | medium | Information disclosure | LogRetention |

## Assets

| Asset | Kind | Personal data | Result | Violations |
|---|---|---|---|---|
| api | service | email, name, birthdate, ip_address, user_free_text | Failed | PP-1, PP-3, PP-4, DER-2 |
| log_access (before_request hook) | function | ip_address | Failed | PP-1, PP-2, PP-4 |
| POST /signup | endpoint | email, name, birthdate | Failed | PP-1, PP-3, PP-4, PP-5 |
| GET /users/<user_id> | endpoint | email, name, birthdate | Failed | PP-1, PP-4, PP-5, DER-2 |
| DELETE /users/<user_id> | endpoint | email, name, birthdate | Failed | PP-4 |
| GET /notes | endpoint | user_free_text | Failed | PP-4 |
| users | table | email, name, birthdate | Failed | PP-1, PP-3, PP-4, PP-5, DER-2 |
| notes | table | user_free_text | Failed | PP-4 |
| access_logs | table | ip_address | Failed | PP-1, PP-2, PP-4 |
| https://analytics.example.com/track | other | email | Failed | PP-1, PP-3, PP-4 |

## Frameworks

| Framework | Addressed | Passed | Failed | Needs Review | Not Addressed criteria |
|---|---|---|---|---|---|
| ISO42001 | 0/9 | 0 | 0 | 0 | A.2, A.3, A.4, A.5, A.6, A.7, A.8, A.9, A.10 |
| NIST-800-207 | 6/7 | 0 | 6 | 0 | T4 |
| SOC2 | 13/22 | 0 | 10 | 3 | CC1, CC2, CC6.2, CC6.6, CC6.8, CC7.1, CC7.5, CC9.1, A1 |
