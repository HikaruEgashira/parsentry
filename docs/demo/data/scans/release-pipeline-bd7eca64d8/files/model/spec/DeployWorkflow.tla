---- MODULE DeployWorkflow ----
\* level: implementation -- derived from ci/deploy.yml
\* triggers: push(main), workflow_dispatch(any ref). checks job: if event == push.
\* deploy job: needs checks, if: always() -> runs regardless of checks result; id-token: write.
EXTENDS Naturals, FiniteSets
CONSTANTS Commits, Refs, DeployRequiresChecksSuccess, DispatchRunsChecks, RoleTrustsMainOnly
VARIABLES prPassed, mainPassed, onMain, deployed, credRefs, prCred, drift, issueOpen
vars == <<prPassed, mainPassed, onMain, deployed, credRefs, prCred, drift, issueOpen>>

Init == /\ prPassed = [c \in Commits |-> FALSE] /\ mainPassed = [c \in Commits |-> FALSE]
        /\ onMain = {} /\ deployed = {} /\ credRefs = {} /\ prCred = FALSE
        /\ drift = FALSE /\ issueOpen = FALSE

\* No pull_request trigger in deploy.yml: PR checks come from a separate workflow + ruleset (assumed).
PRCheck(c) == /\ c \notin onMain /\ \E r \in BOOLEAN : prPassed' = [prPassed EXCEPT ![c] = r]
              /\ UNCHANGED <<mainPassed, onMain, deployed, credRefs, prCred, drift, issueOpen>>
Merge(c) == /\ c \notin onMain /\ prPassed[c] /\ onMain' = onMain \cup {c}
            /\ UNCHANGED <<prPassed, mainPassed, deployed, credRefs, prCred, drift, issueOpen>>
\* on: push branches [main]; checks result is untrusted/nondeterministic
Push(c) == /\ c \in onMain
           /\ \E r \in BOOLEAN :
                /\ mainPassed' = [mainPassed EXCEPT ![c] = r]
                /\ deployed' = IF r \/ ~DeployRequiresChecksSuccess THEN deployed \cup {c} ELSE deployed
           /\ credRefs' = credRefs \cup {"main"}
           /\ UNCHANGED <<prPassed, onMain, prCred, drift, issueOpen>>
\* on: workflow_dispatch -- checks skipped (if: event == push), deploy runs (if: always())
Dispatch(c, ref) ==
   /\ (ref = "main") => c \in onMain
   /\ (RoleTrustsMainOnly => ref = "main")
   /\ credRefs' = credRefs \cup {ref}
   /\ IF DispatchRunsChecks
        THEN \E r \in BOOLEAN : /\ mainPassed' = [mainPassed EXCEPT ![c] = r]
                                /\ deployed' = IF r THEN deployed \cup {c} ELSE deployed
        ELSE /\ deployed' = IF DeployRequiresChecksSuccess THEN deployed ELSE deployed \cup {c}
             /\ UNCHANGED mainPassed
   /\ UNCHANGED <<prPassed, onMain, prCred, drift, issueOpen>>
Drift == /\ ~drift /\ drift' = TRUE /\ UNCHANGED <<prPassed, mainPassed, onMain, deployed, credRefs, prCred, issueOpen>>
\* No scheduled drift-check workflow exists in the corpus: no action opens an Issue.

Next == \/ Drift \/ \E c \in Commits : PRCheck(c) \/ Merge(c) \/ Push(c) \/ \E r \in Refs : Dispatch(c, r)
Spec == Init /\ [][Next]_vars

NoDeployCredentialOnPullRequest == ~prCred /\ credRefs \subseteq {"main"}
OnlyCheckedCommitsDeployed == \A c \in deployed : prPassed[c] /\ mainPassed[c]
DriftTrackedUntilRemediated == drift ~> issueOpen
====
