# Parsentry report: Example Notes privacy service

A Flask note-taking API storing user profiles, notes and IP access logs. Trust boundaries: internet caller → API, API → database, API → third-party analytics.

**Evaluation: Failed** — 7 requirements: 0 Passed, 7 Failed, 0 Needs Review, 0 Not Run

## Requirements

| Requirement | Result | Why |
|---|---|---|
| PP-1 — Only email address and display name are collected, solely to provide the account. | Failed | Signup persists optional birthdate; notes-api — PP-1: Only email address and display name are collected, solely to provide the account; before_request log_access — PP-1: Only email address and display name are collected, solely to provide the account; POST /signup — PP-1: Only email address and display name are collected, solely to provide the account; GET /users/<user_id> — PP-1: Only email address and display name are collected, solely to provide the account; users — PP-1: Only email address and display name are collected, solely to provide the account; access_logs — PP-1: Only email address and display name are collected, solely to provide the account; https://analytics.example.com/track — PP-1: Only email address and display name are collected, solely to provide the account |
| PP-2 — Access logs containing IP addresses are deleted after 30 days. | Failed | LogRetention does not hold in the code (spec/NotesApiImpl_LogRetention.cfg); No retention purge for IP access logs; before_request log_access — PP-2: Access logs containing IP addresses are deleted after 30 days; access_logs — PP-2: Access logs containing IP addresses are deleted after 30 days |
| PP-3 — Personal information is not provided to third parties. | Failed | NoThirdPartySharing does not hold in the code (spec/NotesApiImpl.cfg); Signup unconditionally shares email with third-party analytics; notes-api — PP-3: Personal information is not provided to third parties; POST /signup — PP-3: Personal information is not provided to third parties; GET /users/<user_id> — PP-3: Personal information is not provided to third parties; users — PP-3: Personal information is not provided to third parties; https://analytics.example.com/track — PP-3: Personal information is not provided to third parties |
| PP-4 — On account deletion, personal information is deleted without delay. | Failed | DeletionErasesPII does not hold in the code (spec/NotesApiImpl_DeletionErasesPII.cfg); Account deletion is a soft delete; PII is retained; Deleted users' PII remains readable via GET /users/<id>; notes-api — PP-4: On account deletion, personal information is deleted without delay; before_request log_access — PP-4: On account deletion, personal information is deleted without delay; POST /signup — PP-4: On account deletion, personal information is deleted without delay; GET /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay; DELETE /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay; GET /notes — PP-4: On account deletion, personal information is deleted without delay; users — PP-4: On account deletion, personal information is deleted without delay; notes — PP-4: On account deletion, personal information is deleted without delay; access_logs — PP-4: On account deletion, personal information is deleted without delay; https://analytics.example.com/track — PP-4: On account deletion, personal information is deleted without delay |
| PP-5 — Only the owner can read their profile and notes. | Failed | OwnerOnlyAccess does not hold in the code (spec/NotesApiImpl_OwnerOnlyAccess.cfg); Profile read lacks authentication and ownership check (IDOR); No per-request session authentication sets g.user_id; notes-api — PP-5: Only the owner can read their profile and notes; GET /users/<user_id> — PP-5: Only the owner can read their profile and notes; users — PP-5: Only the owner can read their profile and notes |
| DER-1 — Every request is authenticated per session before any personal data is accessed (derived). | Failed | OwnerOnlyAccess does not hold in the code (spec/NotesApiImpl_OwnerOnlyAccess.cfg); Profile read lacks authentication and ownership check (IDOR); No per-request session authentication sets g.user_id; GET /users/<user_id> — DER-1: Every request is authenticated per session before any personal data is accessed (derived) |
| DER-2 — Access to personal data is logged and monitored for anomalies (derived). | Failed | No retention purge for IP access logs; notes-api — DER-2: Access to personal data is logged and monitored for anomalies (derived); before_request log_access — DER-2: Access to personal data is logged and monitored for anomalies (derived); POST /signup — DER-2: Access to personal data is logged and monitored for anomalies (derived); GET /users/<user_id> — DER-2: Access to personal data is logged and monitored for anomalies (derived); DELETE /users/<user_id> — DER-2: Access to personal data is logged and monitored for anomalies (derived); GET /notes — DER-2: Access to personal data is logged and monitored for anomalies (derived); users — DER-2: Access to personal data is logged and monitored for anomalies (derived); notes — DER-2: Access to personal data is logged and monitored for anomalies (derived); access_logs — DER-2: Access to personal data is logged and monitored for anomalies (derived); https://analytics.example.com/track — DER-2: Access to personal data is logged and monitored for anomalies (derived) |

## Findings

### [error] GET /users/<user_id> — PP-5: Only the owner can read their profile and notes

`asset/violation` · `041a08ea28623001` · requirements: PP-5

No ownership check; any caller can read any profile by id

Location: `src/app.py:25`

### [error] DELETE /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `1661865edece298f` · requirements: PP-4

Sets deleted_at only; email, name, birthdate and notes remain

Location: `src/app.py:35`

### [error] notes-api — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `16ac7d8b7dffa537` · requirements: PP-1

Signup collects and stores birthdate, plus every request's IP is logged

Location: `src/app.py:18`

### [error] https://analytics.example.com/track — PP-3: Personal information is not provided to third parties

`asset/violation` · `1799726eda4173e4` · requirements: PP-3

Third party receives user email

Location: `src/app.py:20`

### [error] https://analytics.example.com/track — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `17de63a37d0503e3` · requirements: PP-4

No deletion request is sent to analytics on account deletion

Location: `src/app.py:35`

### [error] notes-api — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `1bf64b6f308063ba` · requirements: DER-2

Only IP/path is logged; no record of which personal data was accessed and no anomaly monitoring

Location: `src/app.py:8`

### [error] before_request log_access — PP-2: Access logs containing IP addresses are deleted after 30 days

`asset/violation` · `21803f07db6354b3` · requirements: PP-2

Inserts IP into access_logs; no deletion/retention job exists

Location: `db/schema.sql:19`

### [error] before_request log_access — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `32cef63f0843a8b2` · requirements: PP-1

Collects client IP on every request, beyond email and display name

Location: `src/app.py:10`

### [error] users — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `3467ddaa3e12939d` · requirements: PP-1

Column birthdate stores data beyond email and display name

Location: `db/schema.sql:5`

### [error] GET /users/<user_id> — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `3e61f1523e5a5f7a` · requirements: PP-1

Reads and returns birthdate, which policy does not allow collecting

Location: `src/app.py:27`

### [error] https://analytics.example.com/track — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `426fbb9b41134ec6` · requirements: PP-1

Email is used for marketing, not solely to provide the account

Location: `src/app.py:19`

### [error] GET /users/<user_id> — PP-3: Personal information is not provided to third parties

`asset/violation` · `556d081474c544f4` · requirements: PP-3

Unauthenticated endpoint exposes email/name/birthdate to any caller, including third parties

Location: `src/app.py:24`

### [error] GET /users/<user_id> — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `557d20d368256da6` · requirements: PP-4

Query has no deleted_at filter, so soft-deleted users' data is still served

Location: `src/app.py:27`

### [error] users — PP-3: Personal information is not provided to third parties

`asset/violation` · `5ab5ff8c88f93786` · requirements: PP-3

Its email is also sent to analytics at signup

Location: `src/app.py:20`

### [error] GET /users/<user_id> — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `645047dd71bcb7db` · requirements: DER-2

No logging of which profile was read and no anomaly monitoring (enumeration possible)

Location: `src/app.py:27`

### [error] access_logs — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `6493c2bd2cb30bb6` · requirements: PP-1

Stores IP addresses, beyond email and display name

Location: `db/schema.sql:17`

### [error] users — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `6ec44eb0ff025ad7` · requirements: DER-2

No read auditing or monitoring of this table

Location: `src/app.py:27`

### [error] users — PP-5: Only the owner can read their profile and notes

`asset/violation` · `767076688a235a85` · requirements: PP-5

Read without auth by GET /users/<id>

Location: `src/app.py:27`

### [error] before_request log_access — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `7a300eaab374a34b` · requirements: DER-2

Logs IP/path only; no user identity, no data accessed, no anomaly monitoring

Location: `src/app.py:9`

### [error] DELETE /users/<user_id> — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `864edf0f3336faba` · requirements: DER-2

No audit log of deletion and no monitoring

Location: `src/app.py:35`

### [error] notes-api — PP-5: Only the owner can read their profile and notes

`asset/violation` · `8cadeb322d86c822` · requirements: PP-5

GET /users/<id> returns any user's email, name, birthdate without authentication

Location: `src/app.py:24`

### [error] POST /signup — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `8dada55c40b97677` · requirements: DER-2

No audit record of personal data written/shared and no monitoring

Location: `src/app.py:14`

### [error] access_logs — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `923d150a05cfa1e3` · requirements: DER-2

Records IP/path only, not who accessed which personal data; no monitoring

Location: `db/schema.sql:15`

### [error] POST /signup — PP-3: Personal information is not provided to third parties

`asset/violation` · `92740d1cb0e5120a` · requirements: PP-3

POSTs email to https://analytics.example.com/track for marketing

Location: `src/app.py:20`

### [error] POST /signup — PP-1: Only email address and display name are collected, solely to provide the account

`asset/violation` · `95e868dafb1ecf38` · requirements: PP-1

Accepts and stores birthdate, not listed in policy

Location: `src/app.py:18`

### [error] access_logs — PP-2: Access logs containing IP addresses are deleted after 30 days

`asset/violation` · `972f71be6b5e1ce2` · requirements: PP-2

No retention job exists; IP rows kept indefinitely

Location: `db/schema.sql:19`

### [error] GET /notes — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `98c3bce6f476e2bd` · requirements: PP-4

Notes are never deleted on account deletion; query ignores users.deleted_at

Location: `src/app.py:41`

### [error] GET /notes — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `a06a2cae5f1779e1` · requirements: DER-2

No record of note access and no anomaly monitoring

Location: `src/app.py:41`

### [error] users — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `b620af6159e128a6` · requirements: PP-4

Soft delete via deleted_at; rows are kept

Location: `db/schema.sql:6`

### [error] notes — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `b8f1c1b9eb2e42a6` · requirements: DER-2

No access auditing or monitoring

Location: `src/app.py:41`

### [error] notes-api — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `bdc7f5fa340799ff` · requirements: PP-4

DELETE only sets deleted_at; row, notes and access logs remain

Location: `src/app.py:35`

### [error] access_logs — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `cf49abcb6b2481d1` · requirements: PP-4

Not purged on account deletion

Location: `db/schema.sql:15`

### [error] notes-api — PP-3: Personal information is not provided to third parties

`asset/violation` · `d4675ca7502a962a` · requirements: PP-3

Email is POSTed to third-party marketing analytics at signup

Location: `src/app.py:20`

### [error] before_request log_access — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `e103f6da03482da6` · requirements: PP-4

access_logs has no user link and is never purged on account deletion

Location: `db/schema.sql:15`

### [error] GET /users/<user_id> — DER-1: Every request is authenticated per session before any personal data is accessed (derived)

`asset/violation` · `e924d72c290cfaee` · requirements: DER-1

No session authentication before reading profile

Location: `src/app.py:25`

### [error] POST /signup — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `f056ccfb1b992176` · requirements: PP-4

Data it creates is only soft-deleted by DELETE /users

Location: `src/app.py:35`

### [error] notes — PP-4: On account deletion, personal information is deleted without delay

`asset/violation` · `f2e399e9ab35f7d2` · requirements: PP-4

No ON DELETE CASCADE and user rows are only soft-deleted, so notes persist

Location: `db/schema.sql:11`

### [error] https://analytics.example.com/track — DER-2: Access to personal data is logged and monitored for anomalies (derived)

`asset/violation` · `f74e2f60f6a632a7` · requirements: DER-2

Transfer is not logged or monitored

Location: `src/app.py:20`

### [error] No per-request session authentication sets g.user_id

`impl/nonconformance` · `39ed6c507b3ceeb7` · requirements: PP-5, DER-1 · threats: T1

The only before_request hook (log_access) does not authenticate the session or set g.user_id, so DER-1 is not enforced before personal data access; handlers relying on g.user_id have no trustworthy identity.

Location: `privacy-service/src/app.py:8`

### [error] Signup unconditionally shares email with third-party analytics

`impl/nonconformance` · `3f30e634f9987cd9` · requirements: PP-3 · threats: T2

POST /signup (app.py:14-21) calls requests.post("https://analytics.example.com/track", json={"email": body["email"]}) on every request with no guard. The spec's NoSharing guard is absent, so shared' = shared ∪ {u} on every signup and NoThirdPartySharing (PP-3) is violated.

Location: `privacy-service/src/app.py:20`

### [error] Deleted users' PII remains readable via GET /users/<id>

`impl/nonconformance` · `73b03a7328fd3638` · requirements: PP-4 · threats: T4

get_user selects id, email, display_name, birthdate WHERE id = ? without deleted_at IS NULL, so after deletion the retained PII is returned to any caller (combined with T1's missing authentication).

Location: `privacy-service/src/app.py:27`

### [error] Signup persists optional birthdate

`impl/nonconformance` · `7d046eb27bf8ee30` · requirements: PP-1 · threats: T3

src/app.py:17-18 inserts body.get("birthdate") into users. No allow-list filters the request body, so the spec guard CollectOnlyNeeded is absent and stored[u] can contain "birthdate" outside Allowed (PP-1).

Location: `privacy-service/src/app.py:17`

### [error] Account deletion is a soft delete; PII is retained

`impl/nonconformance` · `9097608d00534c87` · requirements: PP-4 · threats: T4

DELETE /users/<id> runs only UPDATE users SET deleted_at = datetime('now'). email, display_name and birthdate are never cleared, and notes for the user are not deleted. The spec's HardDelete guard (stored[u] = {} on delete) is absent, so DeletionErasesPII does not hold.

Location: `privacy-service/src/app.py:35`

### [error] No retention purge for IP access logs

`impl/nonconformance` · `dee1d815b33b6d4c` · requirements: PP-2, DER-2 · threats: T5

Every request inserts the client IP into access_logs (src/app.py:10-11). No DELETE on access_logs, scheduled job, or DB trigger exists, so rows with IPs persist beyond 30 days; the spec guard bounding logAge is absent.

Location: `privacy-service/src/app.py:10`

### [error] Profile read lacks authentication and ownership check (IDOR)

`impl/nonconformance` · `ec565e153be50a20` · requirements: PP-5, DER-1 · threats: T1

GET /users/<int:user_id> executes SELECT id, email, display_name, birthdate FROM users WHERE id = ? and returns it without comparing user_id to an authenticated session user; any unauthenticated caller can enumerate ids and read every profile, violating PP-5 / OwnerOnlyAccess.

Location: `privacy-service/src/app.py:27`

### [error] DeletionErasesPII does not hold in the code (spec/NotesApiImpl_DeletionErasesPII.cfg)

`spec/property-violated` · `33369a07e86c5bc3` · requirements: PP-4 · threats: T4

TLC found a 4-step behaviour of spec/NotesApiImpl.tla that violates DeletionErasesPII. It therefore cannot satisfy: PP-4: On account deletion, personal information is deleted without delay. Steps: Initial predicate → Signup → Signup → DeleteUser.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    deleted = {}
    logAge = 0
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
2: Signup line 10, col 14 to line 12, col 70 of module NotesApiImpl
    deleted = {}
    logAge = 0
    reads = {}
    shared = {u1}
    stored = (u1 :> {"email", "name", "birthdate"} @@ u2 :> {})
3: Signup line 10, col 14 to line 12, col 70 of module NotesApiImpl
    deleted = {}
    logAge = 0
    reads = {}
    shared = {u1, u2}
    stored = (u1 :> {"email", "name", "birthdate"} @@ u2 :> {"email", "name"})
4: DeleteUser line 19, col 21 to line 20, col 48 of module NotesApiImpl
    deleted = {u1}
    logAge = 0
    reads = {}
    shared = {u1, u2}
    stored = (u1 :> {"email", "name", "birthdate"} @@ u2 :> {"email", "name"})
```

</details>

### [error] NoThirdPartySharing does not hold in the code (spec/NotesApiImpl.cfg)

`spec/property-violated` · `625d5203f4ea03db` · requirements: PP-3 · threats: T2

TLC found a 2-step behaviour of spec/NotesApiImpl.tla that violates NoThirdPartySharing. It therefore cannot satisfy: PP-3: Personal information is not provided to third parties. Steps: Initial predicate → Signup.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    deleted = {}
    logAge = 0
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
2: Signup line 10, col 14 to line 12, col 70 of module NotesApiImpl
    deleted = {}
    logAge = 0
    reads = {}
    shared = {u1}
    stored = (u1 :> {"email", "name"} @@ u2 :> {})
```

</details>

### [error] LogRetention does not hold in the code (spec/NotesApiImpl_LogRetention.cfg)

`spec/property-violated` · `be049a45c73a60f5` · requirements: PP-2 · threats: T5

TLC found a 4-step behaviour of spec/NotesApiImpl.tla that violates LogRetention. It therefore cannot satisfy: PP-2: Access logs containing IP addresses are deleted after 30 days. Steps: Initial predicate → Tick → Tick → Tick.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    deleted = {}
    logAge = 0
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
2: Tick line 22, col 9 to line 22, col 95 of module NotesApiImpl
    deleted = {}
    logAge = 1
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
3: Tick line 22, col 9 to line 22, col 95 of module NotesApiImpl
    deleted = {}
    logAge = 2
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
4: Tick line 22, col 9 to line 22, col 95 of module NotesApiImpl
    deleted = {}
    logAge = 3
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
```

</details>

### [error] OwnerOnlyAccess does not hold in the code (spec/NotesApiImpl_OwnerOnlyAccess.cfg)

`spec/property-violated` · `d6e8a0a61cc967bd` · requirements: PP-5, DER-1 · threats: T1

TLC found a 3-step behaviour of spec/NotesApiImpl.tla that violates OwnerOnlyAccess. It therefore cannot satisfy: PP-5: Only the owner can read their profile and notes; DER-1: Every request is authenticated per session before any personal data is accessed (derived). Steps: Initial predicate → Signup → GetUser.

<details><summary>Counterexample</summary>

```
1: Initial predicate
    deleted = {}
    logAge = 0
    reads = {}
    shared = {}
    stored = (u1 :> {} @@ u2 :> {})
2: Signup line 10, col 14 to line 12, col 70 of module NotesApiImpl
    deleted = {}
    logAge = 0
    reads = {}
    shared = {u1}
    stored = (u1 :> {"email", "name"} @@ u2 :> {})
3: GetUser line 14, col 18 to line 15, col 50 of module NotesApiImpl
    deleted = {}
    logAge = 0
    reads = {<<u2, u1>>}
    shared = {u1}
    stored = (u1 :> {"email", "name"} @@ u2 :> {})
```

</details>

### [warning] Schema defines birthdate column on users

`impl/nonconformance` · `0a64ad513e103432` · requirements: PP-1 · threats: T3

db/schema.sql:5 declares birthdate TEXT ('collected at signup'); the data model itself permits storing a field PP-1 says is not collected, so no storage-layer guard exists either.

Location: `privacy-service/db/schema.sql:5`

### [warning] access_logs schema lacks any retention mechanism

`impl/nonconformance` · `1cd28cb301264cf1` · requirements: PP-2, DER-2 · threats: T5

The access_logs table (db/schema.sql:15-19) stores ip NOT NULL with a timestamp but has no TTL/partitioning and the comment confirms no retention job exists.

Location: `privacy-service/db/schema.sql:19`

### [warning] Schema designs users table for soft delete with no purge

`impl/nonconformance` · `e4009e657abbaace` · requirements: PP-4 · threats: T4

users.deleted_at is commented 'soft delete: rows are kept' and no purge job or ON DELETE CASCADE from notes exists, so no other path erases PII after deletion.

Location: `privacy-service/db/schema.sql:6`

### [warning] Soft-deleted users remain readable

`impl/nonconformance` · `fedaca641dd59d2f` · requirements: PP-5, DER-1 · threats: T1

The profile query has no deleted_at IS NULL filter, so profiles soft-deleted via DELETE /users/<id> (app.py:35) are still returned.

Location: `privacy-service/src/app.py:27`

### [note] notes — PP-1: Only email address and display name are collected, solely to provide the account

`asset/unverified` · `16b5cf225be98ad4` · requirements: PP-1

Free-text body may contain arbitrary personal data; no write path in code to judge purpose

Location: `db/schema.sql:12`

### [note] DELETE /users/<user_id> — DER-1: Every request is authenticated per session before any personal data is accessed (derived)

`asset/unverified` · `7889f34e559256d0` · requirements: DER-1

Relies on g.user_id, but nothing in the code sets it; session auth cannot be verified

Location: `src/app.py:33`

### [note] GET /notes — DER-1: Every request is authenticated per session before any personal data is accessed (derived)

`asset/unverified` · `c32615e36deb77b7` · requirements: DER-1

Uses g.user_id but no code sets or validates it

Location: `src/app.py:41`

### [note] https://analytics.example.com/track — PP-5: Only the owner can read their profile and notes

`asset/unverified` · `df606babed4865e5` · requirements: PP-5

Access controls at the third party are outside the inputs

Location: `src/app.py:20`

### [note] DER-2 is not backed by a behavioural property

`trace/requirement-without-property` · `2efdf5bf8b82d3f2` · requirements: DER-2

Reason given: monitoring is an operational control with no modelled state transition. The requirement needs evidence outside the model.

## Threats

| Threat | Severity | STRIDE | Properties |
|---|---|---|---|
| T1 — Unauthenticated profile read (IDOR) | critical | Information disclosure, Elevation of privilege | OwnerOnlyAccess |
| T2 — Email shared with third-party analytics | high | Information disclosure | NoThirdPartySharing |
| T3 — Over-collection of birthdate | medium | Information disclosure | MinimalCollection |
| T4 — Deleted accounts retain personal data | high | Information disclosure, Repudiation | DeletionErasesPII |
| T5 — IP access logs retained indefinitely | medium | Information disclosure | LogRetention |

## Assets

| Asset | Kind | Personal data | Result | Violations |
|---|---|---|---|---|
| notes-api | service | email, name, birthdate, ip_address, user_free_text | Failed | PP-1, PP-3, PP-4, PP-5, DER-2 |
| before_request log_access | function | ip_address | Failed | PP-1, PP-2, PP-4, DER-2 |
| POST /signup | endpoint | email, name, birthdate | Failed | PP-1, PP-3, PP-4, DER-2 |
| GET /users/<user_id> | endpoint | email, name, birthdate | Failed | PP-1, PP-3, PP-4, PP-5, DER-1, DER-2 |
| DELETE /users/<user_id> | endpoint | email, name, birthdate | Failed | PP-4, DER-2 |
| GET /notes | endpoint | user_free_text | Failed | PP-4, DER-2 |
| users | table | email, name, birthdate | Failed | PP-1, PP-3, PP-4, PP-5, DER-2 |
| notes | table | user_free_text | Failed | PP-4, DER-2 |
| access_logs | table | ip_address | Failed | PP-1, PP-2, PP-4, DER-2 |
| https://analytics.example.com/track | other | email | Failed | PP-1, PP-3, PP-4, DER-2 |

## Frameworks

| Framework | Addressed | Passed | Failed | Needs Review | Not Addressed criteria |
|---|---|---|---|---|---|
| ISO42001 | 2/9 | 0 | 2 | 0 | A.2, A.3, A.4, A.5, A.6, A.8, A.9 |
| NIST-800-207 | 4/7 | 0 | 4 | 0 | T1, T2, T5 |
| SOC2 | 10/22 | 0 | 10 | 0 | CC1, CC2, CC3, CC6.6, CC6.8, CC7.1, CC7.3, CC7.4, CC7.5, CC8.1, CC9.1, A1 |
