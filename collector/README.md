# Operational evidence collector

Run independently of Parsentry. The HTTPS endpoint is public and charges may accrue even for rejected requests. The handler authenticates each write; there is no read API. Keep storage private. Use separate deployments for mutually untrusted producers: a bearer can claim any source and observation time. Redact secrets before sending.

## Ingest

`POST /v1/evidence` with `Authorization: Bearer <token>` and `Content-Type: application/json`. Limit: 256 KiB. Supply exactly these fields (example only):

```json
{"source":"approval-service","observed_at":1797120000,"facts":{"gate_before_action":true,"reviewer_count":null}}
```

`source` matches `^[a-z0-9][a-z0-9_-]{0,63}$`. Use actual UTC Unix seconds (integer) and a nonempty map of nonempty names to strings, numbers, booleans or null. Never substitute upload time or a default pass for an unknown observation.

HTTP 200 returns `{id,key}`. The ID is the SHA-256 hex digest of the normalized snapshot (fact names sorted). Retrying the same snapshot targets `evidence/v1/<source>/<id>.json` without replacing an existing object. The Gemara 1.6 `#Evidence` record has `id`, `type: OperationalSnapshot`, `collected-at` derived from `observed_at`, and the submitted data as `payload` (not the original JSON formatting). A digest identifies content, not its origin.

## Deployment

The optional GitHub Actions workflow is a template, not active CI. Install `github-actions.yml.example` as `.github/workflows/collector.yml` with workflow permissions before enabling automation. For direct AWS deployment, set `ARTIFACT_BUCKET` and `TOKEN_ARN` as described below and run from `collector/`:

```sh
packaged=$(mktemp)
aws cloudformation package --template-file template.yaml --s3-bucket "${ARTIFACT_BUCKET:?}" --output-template-file "$packaged" &&
aws cloudformation deploy --template-file "$packaged" --stack-name parsentry-collector --capabilities CAPABILITY_IAM --parameter-overrides TokenSecretArn="${TOKEN_ARN:?}"
```

Generate a different token per deployment (`openssl rand -hex 32`); use at least 32 random printable ASCII characters without spaces or commas. Store it only in secret storage and authorized clients. Never commit it. Restrict each GitHub environment to `main`. Set the corresponding **repository variable** below to `true` only after configuring the environment. Collector or collector-workflow changes on main deploy enabled targets after tests; pull requests only test. No target is enabled by default.

### Cloudflare Workers

1. Create private R2 bucket `parsentry-evidence` in the Worker account. Do not enable a public domain or `r2.dev`. `wrangler.toml` binds it as `EVIDENCE_BUCKET`.
2. In `collector-cloudflare`, set variable `CLOUDFLARE_ACCOUNT_ID` and secrets `CLOUDFLARE_API_TOKEN` (Workers Scripts edit for this account) and `COLLECTOR_TOKEN`. Enable repository variable `COLLECTOR_CLOUDFLARE`. Wrangler uploads the secret with the deployment. Use the reported workers.dev URL.
3. For rotation update the secret and redeploy. The Worker uses conditional writes; the R2 binding itself is not write-only.

### AWS Lambda

1. Create a private deployment artifact bucket and a Secrets Manager secret containing just the token (plain string, not JSON) in the deployment region. Restrict access to Lambda configuration as it contains the resolved token. For rotation use a new secret ARN and redeploy; changing the value alone does not refresh CloudFormation references.
2. In `collector-aws` set variables `AWS_REGION`, `AWS_ARTIFACT_BUCKET`, `COLLECTOR_TOKEN_ARN`, `AWS_ROLE_ARN`. Trust GitHub OIDC only for audience `sts.amazonaws.com` and subject `repo:OWNER/REPO:environment:collector-aws`. Scope deployment privileges to packaging artifacts, deploying the stack and its resources, passing its execution role and resolving the token. Enable repository variable `COLLECTOR_AWS`.
3. The workflow packages `src` before deploying `template.yaml`. Read `EndpointUrl` and `BucketName` from stack `parsentry-collector`. Function URL events use payload v2; `NONE` permits HTTP invocation without AWS signatures, not unauthenticated writes. Node.js 22 provides SDK v3. `EVIDENCE_BUCKET` names the private, versioned, retained bucket. The execution role permits only `PutObject` under `evidence/v1/` with `If-None-Match: *`. Leave optional `S3_ENDPOINT` unset except for a trusted S3-compatible test endpoint with isolated test credentials.

## Separate policy evaluation

With independent read credentials, download the returned key from the expected private bucket to `evidence.json`. Verify the source, provenance and receipt against trusted records. In a trusted, symlink-free model directory import only the snapshot, keeping facts nested so a fact named `observed_at` cannot override the clock:

```sh
set -eu
snapshot=$(mktemp controls/.snapshot.XXXXXX)
trap 'rm -f "$snapshot"' EXIT
jq -se 'if length == 1 and .[0].type == "OperationalSnapshot" and
  .[0].payload.source == "approval-service" and
  (.[0].payload.observed_at | type == "number") and
  (.[0].payload.facts | type == "object")
  then .[0].payload | {observed_at, facts} else error("unexpected evidence") end' evidence.json > "$snapshot"
mv "$snapshot" controls/facts.json
parsentry scan --model controls --no-agent
```

Configure a trusted [snapshot check](../README.md#rechecking-operational-evidence) for `facts.json`, pointer `/facts/gate_before_action`, `equals: true` and an appropriate `max_age`. Treat failed imports as requiring review; do not reuse a prior result. The collector never creates evaluations or `--check-results`.

## Local validation

Run `PARSENTRY_BIN=target/debug/parsentry PARSENTRY_TLA2TOOLS=/path/to/tla2tools.jar node collector/integration/smoke.mjs` with CUE and Java available to check the separate PE against passed, failed and unknown observations.

From the repository root run `node --test collector/test/*.test.mjs`, then `cd collector` and run `npx --yes wrangler@4.100.0 deploy --dry-run` and `cfn-lint template.yaml --ignore-checks W3002`. W3002 concerns the local code directory consumed by `aws cloudformation package`.
