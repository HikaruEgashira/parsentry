------------------------------- MODULE Pipeline -------------------------------
(* The example release pipeline as docs/design.md describes it.               *)
EXTENDS Naturals

CONSTANTS
    Commits,        \* changes proposed in one model run
    PRHasIdToken,   \* a pull request job may request an OIDC token
    TrustOnlyMain,  \* the deploy role trusts only refs/heads/main
    AllowHotfix     \* a maintainer may deploy main manually, skipping checks

Runs == {"pr", "push", "dispatch"}
Ref == [pr |-> "refs/pull", push |-> "refs/heads/main", dispatch |-> "refs/heads/main"]

VARIABLES prResult, merged, pushResult, creds, deployed, live, issue

vars == <<prResult, merged, pushResult, creds, deployed, live, issue>>

Init ==
    /\ prResult = [c \in Commits |-> "none"]
    /\ merged = {}
    /\ pushResult = [c \in Commits |-> "none"]
    /\ creds = {}
    /\ deployed = {}
    /\ live = "match"
    /\ issue = "none"

PRChecks(c) ==
    /\ prResult[c] = "none"
    /\ \E r \in {"pass", "fail"} : prResult' = [prResult EXCEPT ![c] = r]
    /\ UNCHANGED <<merged, pushResult, creds, deployed, live, issue>>

Merge(c) ==
    /\ prResult[c] = "pass"
    /\ c \notin merged
    /\ merged' = merged \cup {c}
    /\ UNCHANGED <<prResult, pushResult, creds, deployed, live, issue>>

PushChecks(c) ==
    /\ c \in merged
    /\ pushResult[c] = "none"
    /\ \E r \in {"pass", "fail"} : pushResult' = [pushResult EXCEPT ![c] = r]
    /\ UNCHANGED <<prResult, merged, creds, deployed, live, issue>>

AssumeRole(r) ==
    /\ r = "pr" => PRHasIdToken
    /\ TrustOnlyMain => Ref[r] = "refs/heads/main"
    /\ creds' = creds \cup {r}
    /\ UNCHANGED <<prResult, merged, pushResult, deployed, live, issue>>

Deploy(c) ==
    /\ "push" \in creds
    /\ pushResult[c] = "pass"
    /\ deployed' = deployed \cup {c}
    /\ live' = "match"
    /\ UNCHANGED <<prResult, merged, pushResult, creds, issue>>

Hotfix(c) ==
    /\ AllowHotfix
    /\ "dispatch" \in creds
    /\ c \in merged
    /\ deployed' = deployed \cup {c}
    /\ live' = "match"
    /\ UNCHANGED <<prResult, merged, pushResult, creds, issue>>

Drift ==
    /\ live = "match"
    /\ live' = "drift"
    /\ UNCHANGED <<prResult, merged, pushResult, creds, deployed, issue>>

DriftCheck ==
    /\ live = "drift"
    /\ issue /= "open"
    /\ issue' = "open"
    /\ UNCHANGED <<prResult, merged, pushResult, creds, deployed, live>>

Remediate ==
    /\ issue = "open"
    /\ live' = "match"
    /\ issue' = "closed"
    /\ UNCHANGED <<prResult, merged, pushResult, creds, deployed>>

Next ==
    \/ \E c \in Commits : PRChecks(c) \/ Merge(c) \/ PushChecks(c) \/ Deploy(c) \/ Hotfix(c)
    \/ \E r \in Runs : AssumeRole(r)
    \/ Drift \/ DriftCheck \/ Remediate

Spec == Init /\ [][Next]_vars /\ WF_vars(DriftCheck) /\ WF_vars(Remediate)

\* RP-01.01
NoDeployCredentialOnPullRequest == "pr" \notin creds

\* RP-01.02
DeployRequiresPassingChecks ==
    \A c \in deployed : prResult[c] = "pass" /\ pushResult[c] = "pass"

\* RP-02.01: a drift is tracked before production matches again.
DriftTracked == (live = "drift") ~> (issue = "open")

\* Sanity: a deploy is reachable at all.
NoDeploy == deployed = {}
===============================================================================
