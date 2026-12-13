-------------------------------- MODULE Notes --------------------------------
(* src/app.py as written. Attack surfaces: POST /signup, GET /users/<id>,     *)
(* DELETE /users/<id>, GET /notes. GET /users/<id> performs no auth check.    *)
EXTENDS Naturals, FiniteSets

CONSTANTS Users, ReadRequiresOwner   \* FALSE: get_user checks nothing

VARIABLES registered, deleted, reads

vars == <<registered, deleted, reads>>

Init == registered = {} /\ deleted = {} /\ reads = {}

Signup(u) == u \notin registered /\ registered' = registered \cup {u} /\ UNCHANGED <<deleted, reads>>

\* The owner check get_user would need (absent: ReadRequiresOwner = FALSE).
ReadGate(c, u) == ReadRequiresOwner => c = u

\* GET /users/<id>: caller c reads profile u.
GetUser(c, u) ==
    /\ u \in registered
    /\ ReadGate(c, u)
    /\ reads' = reads \cup {<<c, u>>}
    /\ UNCHANGED <<registered, deleted>>

\* DELETE /users/<id>: soft delete; the row stays readable.
Delete(u) == u \in registered /\ deleted' = deleted \cup {u} /\ UNCHANGED <<registered, reads>>

Next == \E c, u \in Users : Signup(u) \/ GetUser(c, u) \/ Delete(u)
Spec == Init /\ [][Next]_vars

\* PP-5: only the owner reads a profile.
OnlyOwnerReads == \A r \in reads : r[1] = r[2]
NoRead == reads = {}
==============================================================================
