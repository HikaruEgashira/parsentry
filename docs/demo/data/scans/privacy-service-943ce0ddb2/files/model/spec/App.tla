---- MODULE App ----
\* level: implementation -- src/app.py + db/schema.sql as written
EXTENDS Naturals, Integers, FiniteSets
CONSTANTS Users, Retention, AuthOnGetUser
Allowed == {"email","name"}
\* untrusted signup body: birthdate is optional and not filtered
Bodies == {{"email","name"}, {"email","name","birthdate"}}
VARIABLES stored, shared, deleted, reads, logAge
vars == <<stored, shared, deleted, reads, logAge>>
Init == stored = [u \in Users |-> {}] /\ shared = {} /\ deleted = {} /\ reads = {} /\ logAge = -1
\* before_request log_access runs on every request; no retention job exists
Req == logAge' = IF logAge = -1 THEN 0 ELSE logAge
\* POST /signup: stores birthdate; posts email to analytics.example.com
Signup(u, b) == stored[u] = {} /\ u \notin deleted
  /\ stored' = [stored EXCEPT ![u] = b] /\ shared' = shared \cup {u} /\ Req
  /\ UNCHANGED <<deleted, reads>>
\* GET /users/<id>: no authentication
GetUser(c, u) == stored[u] # {} /\ (AuthOnGetUser => c = u)
  /\ reads' = reads \cup {<<c,u>>} /\ Req /\ UNCHANGED <<stored, shared, deleted>>
\* DELETE /users/<id>: owner check, then soft delete (row kept)
DeleteUser(c, u) == c = u /\ stored[u] # {} /\ u \notin deleted
  /\ deleted' = deleted \cup {u} /\ Req /\ UNCHANGED <<stored, shared, reads>>
\* GET /notes: scoped to g.user_id
ListNotes(c) == reads' = reads \cup {<<c,c>>} /\ Req /\ UNCHANGED <<stored, shared, deleted>>
Tick == logAge >= 0 /\ logAge <= Retention /\ logAge' = logAge + 1 /\ UNCHANGED <<stored, shared, deleted, reads>>
Next == \/ \E u \in Users, b \in Bodies : Signup(u, b)
        \/ \E c, u \in Users : GetUser(c, u) \/ DeleteUser(c, u)
        \/ \E c \in Users : ListNotes(c)
        \/ Tick
Spec == Init /\ [][Next]_vars
MinimalCollection == \A u \in Users : stored[u] \subseteq Allowed
NoThirdPartySharing == shared = {}
DeletionErases == \A u \in deleted : stored[u] = {}
OwnerOnlyAccess == \A p \in reads : p[1] = p[2]
LogRetention == logAge <= Retention
====
