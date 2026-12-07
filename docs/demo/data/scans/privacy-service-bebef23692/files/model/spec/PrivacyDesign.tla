---- MODULE PrivacyDesign ----
EXTENDS Naturals, FiniteSets
CONSTANTS Users, Limit, CollectOnlyNeeded, NoSharing, HardDelete, RetentionJob, OwnerCheck
Fields == {"email","name","birthdate"}
Allowed == {"email","name"}
VARIABLES stored, shared, deleted, reads, logAge
vars == <<stored, shared, deleted, reads, logAge>>
Init == stored = [u \in Users |-> {}] /\ shared = {} /\ deleted = {} /\ reads = {} /\ logAge = 0
Signup(u) ==
  /\ u \notin deleted
  /\ stored[u] = {}
  /\ \E extra \in {{}, {"birthdate"}} :
       stored' = [stored EXCEPT ![u] = Allowed \cup (IF CollectOnlyNeeded THEN {} ELSE extra)]
  /\ shared' = (IF NoSharing THEN shared ELSE shared \cup {u})
  /\ UNCHANGED <<deleted, reads, logAge>>
ReadProfile(c, o) ==
  /\ stored[o] # {}
  /\ (OwnerCheck => c = o)
  /\ reads' = reads \cup {<<c, o>>} /\ UNCHANGED <<stored, shared, deleted, logAge>>
Delete(u) ==
  /\ u \notin deleted
  /\ deleted' = deleted \cup {u}
  /\ stored' = (IF HardDelete THEN [stored EXCEPT ![u] = {}] ELSE stored)
  /\ UNCHANGED <<shared, reads, logAge>>
Tick == logAge <= Limit /\ (RetentionJob => logAge < Limit) /\ logAge' = logAge + 1
  /\ UNCHANGED <<stored, shared, deleted, reads>>
Purge == RetentionJob /\ logAge > 0 /\ logAge' = 0 /\ UNCHANGED <<stored, shared, deleted, reads>>
Next == \/ \E u \in Users : (Signup(u) \/ Delete(u))
        \/ \E c, o \in Users : ReadProfile(c, o)
        \/ Tick \/ Purge
Spec == Init /\ [][Next]_vars
MinimalCollection == \A u \in Users : stored[u] \subseteq Allowed
NoThirdPartySharing == shared = {}
DeletionErasesPII == \A u \in deleted : stored[u] = {}
OwnerOnlyAccess == \A p \in reads : p[1] = p[2]
LogRetention == logAge <= Limit
====
