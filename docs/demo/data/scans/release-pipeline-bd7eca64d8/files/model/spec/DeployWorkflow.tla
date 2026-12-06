---- MODULE DeployWorkflow ----
\* level: implementation -- derived from release-pipeline/ci/deploy.yml
\* Attack surfaces: on.push(main), on.workflow_dispatch (dispatcher-chosen ref),
\* and an attacker-authored workflow in a pull request requesting id-token: write.
EXTENDS Naturals, FiniteSets
CONSTANTS Commits,
          DeployRequiresChecksSuccess, \* jobs.deploy.if: always()  => FALSE in code
          DispatchRunsChecks,          \* jobs.checks.if: push only => FALSE in code
          TrustPinnedToMain            \* AWS role trust policy (not in repo); assumed TRUE
Refs == {"main", "feature", "pull"}
VARIABLES checked, deployed, prCred
vars == <<checked, deployed, prCred>>

Init == checked = {} /\ deployed = {} /\ prCred = FALSE

OIDC(ref) == ~TrustPinnedToMain \/ ref = "main"

\* push to main: checks job runs `make test`; outcome is untrusted (pass/fail).
\* deploy has needs:[checks] but if: always(), so it runs even when checks fail.
Push(c) == \E ok \in BOOLEAN :
  /\ checked' = IF ok THEN checked \cup {c} ELSE checked
  /\ deployed' = IF (~DeployRequiresChecksSuccess \/ ok) /\ OIDC("main")
                 THEN deployed \cup {c} ELSE deployed
  /\ UNCHANGED prCred

\* workflow_dispatch: ref chosen by the dispatcher; checks job skipped in code.
Dispatch(c) == \E ref \in Refs, ok \in BOOLEAN :
  /\ IF DispatchRunsChecks
       THEN /\ checked' = IF ok THEN checked \cup {c} ELSE checked
            /\ deployed' = IF (ok \/ ~DeployRequiresChecksSuccess) /\ OIDC(ref)
                           THEN deployed \cup {c} ELSE deployed
       ELSE /\ checked' = checked
            /\ deployed' = IF ~DeployRequiresChecksSuccess /\ OIDC(ref)
                           THEN deployed \cup {c} ELSE deployed
  /\ UNCHANGED prCred

\* PR author adds/edits a workflow requesting id-token: write and the deploy role.
PrJob == /\ prCred' = (prCred \/ OIDC("pull"))
         /\ UNCHANGED <<checked, deployed>>

Next == (\E c \in Commits : Push(c) \/ Dispatch(c)) \/ PrJob
Spec == Init /\ [][Next]_vars

NoWriteCredentialOnPullRequest == ~prCred
OnlyCheckedCommitsDeployed == deployed \subseteq checked
NoDeployment == deployed = {}
====
