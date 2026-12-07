---- MODULE NotesApiImpl ----
\* Derived from src/app.py and db/schema.sql: only checks the code performs are guards.
EXTENDS Naturals, FiniteSets
CONSTANTS Users, Limit
Allowed == {"email","name"}
VARIABLES stored, shared, deleted, reads, logAge
vars == <<stored, shared, deleted, reads, logAge>>
Init == stored = [u \in Users |-> {}] /\ shared = {} /\ deleted = {} /\ reads = {} /\ logAge = 0
\* POST /signup: body.get("birthdate") optional (attacker/user chooses), always posts email to analytics
Signup(u) == stored[u] = {}
  /\ \E bd \in {{}, {"birthdate"}} : stored' = [stored EXCEPT ![u] = Allowed \cup bd]
  /\ shared' = shared \cup {u} /\ UNCHANGED <<deleted, reads, logAge>>
\* GET /users/<id>: no authentication, no deleted_at filter
GetUser(c, o) == stored[o] # {} /\ reads' = reads \cup {<<c, o>>}
  /\ UNCHANGED <<stored, shared, deleted, logAge>>
\* GET /notes: scoped to g.user_id
ListNotes(c) == reads' = reads \cup {<<c, c>>} /\ UNCHANGED <<stored, shared, deleted, logAge>>
\* DELETE /users/<id>: owner check, then soft delete (row kept)
DeleteUser(c, o) == c = o /\ o \notin deleted /\ deleted' = deleted \cup {o}
  /\ UNCHANGED <<stored, shared, reads, logAge>>
\* before_request log_access; no retention job exists
Tick == logAge <= Limit /\ logAge' = logAge + 1 /\ UNCHANGED <<stored, shared, deleted, reads>>
Next == \/ \E u \in Users : Signup(u) \/ ListNotes(u)
        \/ \E c, o \in Users : GetUser(c, o) \/ DeleteUser(c, o)
        \/ Tick
Spec == Init /\ [][Next]_vars
MinimalCollection == \A u \in Users : stored[u] \subseteq Allowed
NoThirdPartySharing == shared = {}
DeletionErasesPII == \A u \in deleted : stored[u] = {}
OwnerOnlyAccess == \A p \in reads : p[1] = p[2]
LogRetention == logAge <= Limit
====
