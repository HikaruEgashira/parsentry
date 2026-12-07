---- MODULE Storage ----
\* Implementation model of change-control/infra/storage.tf + tests/storage.tftest.hcl.
\* Attack surfaces: terraform apply (bucket, then SSE config), object writes, out-of-band drift.
EXTENDS Naturals, FiniteSets
CONSTANTS Objects, Algorithms, ConfiguredAlg, AllowDrift, DriftDetected
VARIABLES bucket, sse, stored
vars == <<bucket, sse, stored>>
Init == bucket = FALSE /\ sse = "none" /\ stored = [o \in Objects |-> "absent"]
\* aws_s3_bucket.data: created first, no encryption of its own
ApplyBucket == ~bucket /\ bucket' = TRUE /\ UNCHANGED <<sse, stored>>
\* aws_s3_bucket_server_side_encryption_configuration.data (depends on bucket id)
ApplySSE == bucket /\ sse # ConfiguredAlg /\ sse' = ConfiguredAlg /\ UNCHANGED <<bucket, stored>>
\* out-of-band change of the SSE rule (console / other principal); no drift check in code
Drift == AllowDrift /\ bucket /\ \E a \in Algorithms \ {ConfiguredAlg}: sse' = a /\ UNCHANGED <<bucket, stored>>
\* a writer stores an object; it is encrypted with whatever default is in force
Put(o) == bucket /\ stored[o] = "absent" /\ (DriftDetected => sse = ConfiguredAlg)
          /\ stored' = [stored EXCEPT ![o] = sse] /\ UNCHANGED <<bucket, sse>>
Next == ApplyBucket \/ ApplySSE \/ Drift \/ \E o \in Objects: Put(o)
Spec == Init /\ [][Next]_vars
\* CC-02.01: every stored object is encrypted at rest with KMS
EncryptedAtRest == \A o \in Objects: stored[o] # "absent" => stored[o] = "aws:kms"
NoObjectStored == \A o \in Objects: stored[o] = "absent"
====
