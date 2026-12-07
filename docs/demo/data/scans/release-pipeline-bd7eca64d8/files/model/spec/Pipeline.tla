---- MODULE Pipeline ----
\* level: design -- release pipeline as described in docs/design.md
EXTENDS Naturals, FiniteSets
CONSTANTS Commits, RulesetRequiresChecks, HotfixSkipsChecks, PrIdToken, DriftCheckEnabled
VARIABLES prPassed, mainPassed, merged, deployed, prCred, drift, issueOpen
vars == <<prPassed, mainPassed, merged, deployed, prCred, drift, issueOpen>>

Init == /\ prPassed = [c \in Commits |-> FALSE] /\ mainPassed = [c \in Commits |-> FALSE]
        /\ merged = {} /\ deployed = {} /\ prCred = FALSE /\ drift = FALSE /\ issueOpen = FALSE

PRCheck(c) == /\ c \notin merged /\ \E r \in BOOLEAN : prPassed' = [prPassed EXCEPT ![c] = r]
              /\ UNCHANGED <<mainPassed, merged, deployed, prCred, drift, issueOpen>>
PRJobCreds == /\ PrIdToken /\ prCred' = TRUE
              /\ UNCHANGED <<prPassed, mainPassed, merged, deployed, drift, issueOpen>>
Merge(c) == /\ c \notin merged /\ (RulesetRequiresChecks => prPassed[c])
            /\ merged' = merged \cup {c}
            /\ UNCHANGED <<prPassed, mainPassed, deployed, prCred, drift, issueOpen>>
MainCheckAndDeploy(c) == /\ c \in merged
            /\ \E r \in BOOLEAN : /\ mainPassed' = [mainPassed EXCEPT ![c] = r]
                                  /\ deployed' = IF r THEN deployed \cup {c} ELSE deployed
            /\ UNCHANGED <<prPassed, merged, prCred, drift, issueOpen>>
Hotfix(c) == /\ HotfixSkipsChecks /\ c \in merged /\ deployed' = deployed \cup {c}
             /\ UNCHANGED <<prPassed, mainPassed, merged, prCred, drift, issueOpen>>
Drift == /\ ~drift /\ drift' = TRUE /\ UNCHANGED <<prPassed, mainPassed, merged, deployed, prCred, issueOpen>>
DriftCheck == /\ DriftCheckEnabled /\ drift /\ ~issueOpen /\ issueOpen' = TRUE
              /\ UNCHANGED <<prPassed, mainPassed, merged, deployed, prCred, drift>>
Remediate == /\ drift /\ issueOpen /\ drift' = FALSE
             /\ UNCHANGED <<prPassed, mainPassed, merged, deployed, prCred, issueOpen>>
RecheckClose == /\ issueOpen /\ ~drift /\ issueOpen' = FALSE
                /\ UNCHANGED <<prPassed, mainPassed, merged, deployed, prCred, drift>>

Next == \/ PRJobCreds \/ Drift \/ DriftCheck \/ Remediate \/ RecheckClose
        \/ \E c \in Commits : PRCheck(c) \/ Merge(c) \/ MainCheckAndDeploy(c) \/ Hotfix(c)
Spec == Init /\ [][Next]_vars /\ WF_vars(DriftCheck) /\ WF_vars(RecheckClose)

NoDeployCredentialOnPullRequest == ~prCred
OnlyCheckedCommitsDeployed == \A c \in deployed : prPassed[c] /\ mainPassed[c]
DriftTrackedUntilRemediated == drift ~> issueOpen
====
