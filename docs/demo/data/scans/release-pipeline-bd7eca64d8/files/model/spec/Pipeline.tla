---- MODULE Pipeline ----
EXTENDS Naturals, FiniteSets
CONSTANTS Commits, RulesetRequiresChecks, PrRequestsIdToken, RoleTrustsMainOnly,
          DispatchSkipsChecks, DriftCheckEnabled, CloseRequiresRecheck
VARIABLES prPass, merged, mainPass, deployed, prCred, drift, issueOpen, closedEarly
vars == <<prPass, merged, mainPass, deployed, prCred, drift, issueOpen, closedEarly>>

Init == prPass = {} /\ merged = {} /\ mainPass = {} /\ deployed = {}
     /\ prCred = FALSE /\ drift = FALSE /\ issueOpen = FALSE /\ closedEarly = FALSE

PrChecksPass(c) == c \notin prPass /\ prPass' = prPass \cup {c}
     /\ UNCHANGED <<merged, mainPass, deployed, prCred, drift, issueOpen, closedEarly>>
\* PR job tries to assume the deploy role through OIDC
PrAssumeRole == PrRequestsIdToken /\ ~RoleTrustsMainOnly /\ prCred' = TRUE
     /\ UNCHANGED <<prPass, merged, mainPass, deployed, drift, issueOpen, closedEarly>>
Merge(c) == c \notin merged /\ (RulesetRequiresChecks => c \in prPass)
     /\ merged' = merged \cup {c}
     /\ UNCHANGED <<prPass, mainPass, deployed, prCred, drift, issueOpen, closedEarly>>
\* push to main: checks run, deploy only on pass (checks modeled as passing)
PushDeploy(c) == c \in merged /\ mainPass' = mainPass \cup {c} /\ deployed' = deployed \cup {c}
     /\ UNCHANGED <<prPass, merged, prCred, drift, issueOpen, closedEarly>>
\* workflow_dispatch hotfix path
DispatchDeploy(c) == c \in merged /\ c \notin deployed
     /\ (IF DispatchSkipsChecks THEN deployed' = deployed \cup {c} /\ UNCHANGED mainPass
         ELSE mainPass' = mainPass \cup {c} /\ deployed' = deployed \cup {c})
     /\ UNCHANGED <<prPass, merged, prCred, drift, issueOpen, closedEarly>>
OutOfBand == ~drift /\ drift' = TRUE
     /\ UNCHANGED <<prPass, merged, mainPass, deployed, prCred, issueOpen, closedEarly>>
DriftCheck == DriftCheckEnabled /\ drift /\ ~issueOpen /\ issueOpen' = TRUE
     /\ UNCHANGED <<prPass, merged, mainPass, deployed, prCred, drift, closedEarly>>
Remediate == drift /\ issueOpen /\ drift' = FALSE
     /\ UNCHANGED <<prPass, merged, mainPass, deployed, prCred, issueOpen, closedEarly>>
CloseIssue == issueOpen /\ (CloseRequiresRecheck => ~drift) /\ issueOpen' = FALSE
     /\ closedEarly' = (closedEarly \/ drift)
     /\ UNCHANGED <<prPass, merged, mainPass, deployed, prCred, drift>>

Next == PrAssumeRole \/ OutOfBand \/ DriftCheck \/ Remediate \/ CloseIssue
     \/ \E c \in Commits : PrChecksPass(c) \/ Merge(c) \/ PushDeploy(c) \/ DispatchDeploy(c)
Spec == Init /\ [][Next]_vars /\ WF_vars(DriftCheck)

TypeOK == prPass \subseteq Commits /\ deployed \subseteq Commits
NoWriteCredentialOnPullRequest == ~prCred
OnlyCheckedCommitsDeployed == \A c \in deployed : c \in prPass /\ c \in mainPass
DriftIssueNotClosedEarly == ~closedEarly
DriftTracked == drift ~> issueOpen
NoDeployment == deployed = {}
====
