---- MODULE Privacy ----
\* level: design -- derived from privacy-policy.md PP-1..PP-5
EXTENDS Naturals, Integers, FiniteSets
CONSTANTS Users, MinimiseCollection, NoSharing, HardDelete, OwnerOnlyRead, RetentionJob, Retention
Fields == {"email","name","birthdate"}
Allowed == {"email","name"}
VARIABLES stored, shared, deleted, reads, logAge
vars == <<stored, shared, deleted, reads, logAge>>
Init == stored = [u \in Users |-> {}] /\ shared = {} /\ deleted = {} /\ reads = {} /\ logAge = -1
Signup(u, fs) == u \notin deleted /\ stored[u] = {} /\ fs # {}
  /\ (MinimiseCollection => fs \subseteq Allowed)
  /\ stored' = [stored EXCEPT ![u] = fs] /\ UNCHANGED <<shared, deleted, reads, logAge>>
Share(u) == ~NoSharing /\ stored[u] # {} /\ shared' = shared \cup {u} /\ UNCHANGED <<stored, deleted, reads, logAge>>
Delete(u) == stored[u] # {} /\ u \notin deleted /\ deleted' = deleted \cup {u}
  /\ stored' = (IF HardDelete THEN [stored EXCEPT ![u] = {}] ELSE stored)
  /\ UNCHANGED <<shared, reads, logAge>>
Read(c, u) == stored[u] # {} /\ (OwnerOnlyRead => c = u) /\ reads' = reads \cup {<<c,u>>}
  /\ UNCHANGED <<stored, shared, deleted, logAge>>
Log == logAge = -1 /\ logAge' = 0 /\ UNCHANGED <<stored, shared, deleted, reads>>
Tick == logAge >= 0 /\ logAge <= Retention /\ (RetentionJob => logAge < Retention)
  /\ logAge' = logAge + 1 /\ UNCHANGED <<stored, shared, deleted, reads>>
Purge == RetentionJob /\ logAge >= 0 /\ logAge' = -1 /\ UNCHANGED <<stored, shared, deleted, reads>>
Next == \/ \E u \in Users, fs \in SUBSET Fields : Signup(u, fs)
        \/ \E u \in Users : Share(u) \/ Delete(u)
        \/ \E c, u \in Users : Read(c, u)
        \/ Log \/ Tick \/ Purge
Spec == Init /\ [][Next]_vars
MinimalCollection == \A u \in Users : stored[u] \subseteq Allowed
NoThirdPartySharing == shared = {}
DeletionErases == \A u \in deleted : stored[u] = {}
OwnerOnlyAccess == \A p \in reads : p[1] = p[2]
LogRetention == logAge <= Retention
====
