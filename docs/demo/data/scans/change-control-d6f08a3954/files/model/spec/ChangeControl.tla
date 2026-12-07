---------------------------- MODULE ChangeControl ----------------------------
(* The change process: a change is approved, tested and deployed. An emergency *)
(* path deploys an approved change before its tests have run.                  *)
CONSTANTS
    Changes,                    \* changes in one model run
    People,                     \* who may author or approve
    NoOne,                      \* no approver yet
    RequireIndependentApproval, \* the author may not approve their own change
    AllowEmergency              \* an approved change may deploy before its tests

VARIABLES author, approver, tested, deployed

vars == <<author, approver, tested, deployed>>

Init ==
    /\ author \in [Changes -> People]
    /\ approver = [c \in Changes |-> NoOne]
    /\ tested = {}
    /\ deployed = {}

Approve(c, p) ==
    /\ approver[c] = NoOne
    /\ RequireIndependentApproval => p /= author[c]
    /\ approver' = [approver EXCEPT ![c] = p]
    /\ UNCHANGED <<author, tested, deployed>>

Test(c) ==
    /\ c \notin tested
    /\ tested' = tested \cup {c}
    /\ UNCHANGED <<author, approver, deployed>>

Deploy(c) ==
    /\ approver[c] /= NoOne
    /\ c \in tested
    /\ deployed' = deployed \cup {c}
    /\ UNCHANGED <<author, approver, tested>>

EmergencyDeploy(c) ==
    /\ AllowEmergency
    /\ approver[c] /= NoOne
    /\ deployed' = deployed \cup {c}
    /\ UNCHANGED <<author, approver, tested>>

Next ==
    \E c \in Changes :
        \/ \E p \in People : Approve(c, p)
        \/ Test(c) \/ Deploy(c) \/ EmergencyDeploy(c)

Spec == Init /\ [][Next]_vars

\* CC-01.01
IndependentlyApproved ==
    \A c \in deployed : approver[c] /= NoOne /\ approver[c] /= author[c]

\* CC-01.02
DeployedChangesTested == \A c \in deployed : c \in tested

\* Sanity: a deploy is reachable at all.
NoDeploy == deployed = {}
==============================================================================
