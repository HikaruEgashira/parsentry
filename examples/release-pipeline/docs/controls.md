# Release pipeline controls

Control objectives for the release pipeline of the example service. Each assessment
requirement is a MUST condition evaluated continuously.

## RP-01 Change path to production

- **RP-01.01** A pull request's job MUST NOT obtain production deploy credentials.
- **RP-01.02** Only commits whose checks passed on both the pull request and main MUST be deployed.

## RP-02 Drift management

- **RP-02.01** Every out-of-band change to production MUST be tracked in an Issue until it is remediated.

## RP-03 Data protection

- **RP-03.01** Production storage MUST be encrypted at rest with a customer-managed key.
