------------------------------- MODULE Workflow -------------------------------
(* ci/deploy.yml as written: the attack surfaces are the push and            *)
(* workflow_dispatch triggers; the deploy job needs [checks] but runs with   *)
(* `if: always()`, so it does not require the checks job to have succeeded.  *)
EXTENDS Naturals

CONSTANTS
    DeployRequiresSuccess   \* deploy has the default success() gate (FALSE: if: always())

Events == {"push", "dispatch"}

VARIABLES event, checks, deployed

vars == <<event, checks, deployed>>

Init == event = "none" /\ checks = "none" /\ deployed = FALSE

Trigger ==
    /\ event = "none"
    /\ \E e \in Events : event' = e
    /\ UNCHANGED <<checks, deployed>>

\* jobs.checks: `if: github.event_name == 'push'`; otherwise skipped.
Checks ==
    /\ event /= "none" /\ checks = "none"
    /\ IF event = "push"
         THEN \E r \in {"success", "failure"} : checks' = r
         ELSE checks' = "skipped"
    /\ UNCHANGED <<event, deployed>>

\* The job's success() gate (the default; `if: always()` removes it).
DeployGate == DeployRequiresSuccess => checks = "success"

\* jobs.deploy: needs [checks]; runs once checks finished.
Deploy ==
    /\ checks /= "none" /\ ~deployed
    /\ DeployGate
    /\ deployed' = TRUE
    /\ UNCHANGED <<event, checks>>

Next == Trigger \/ Checks \/ Deploy
Spec == Init /\ [][Next]_vars

\* RP-01.02 against the code.
DeployRequiresPassingChecks == deployed => checks = "success"
NoDeploy == ~deployed
===============================================================================
