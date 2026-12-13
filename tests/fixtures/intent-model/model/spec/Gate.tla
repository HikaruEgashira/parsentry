---------------------------- MODULE Gate ----------------------------
(* A runner that receives input from anyone and executes it.           *)
VARIABLES input, ran

vars == <<input, ran>>

Init == input = "none" /\ ran = FALSE

\* Environment: anyone submits trusted or untrusted input.
Submit == input = "none" /\ input' \in {"trusted", "untrusted"} /\ UNCHANGED ran

\* Control for R1: only trusted input runs.
OnlyTrusted == input = "trusted"

\* Claimed control for R2, but it constrains nothing.
Logged == TRUE

Run == /\ input /= "none" /\ ~ran
       /\ OnlyTrusted
       /\ Logged
       /\ ran' = TRUE
       /\ UNCHANGED input

Next == Submit \/ Run
Spec == Init /\ [][Next]_vars

\* R3: violated by the model, and checked first in the same config: the other
\* properties must still be mutation-tested on their own.
NeverRuns == ~ran
\* R1: holds because of OnlyTrusted.
NoUntrustedRun == ran => input = "trusted"
\* R2: restates the type of ran; holds whatever the controls are.
RunRecorded == ran \in BOOLEAN
=====================================================================
