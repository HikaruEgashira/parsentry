#!/bin/sh
# Stand-in for an agent CLI in end-to-end tests. Reads the prompt on stdin and
# writes what a real agent would: the threat model, or a conformance review.
set -eu
cat >/dev/null
dir=$(dirname "$PARSENTRY_PROMPT_FILE")
case "$PARSENTRY_TASK" in
  model) mkdir -p "$dir/model" && cp -R "$FIXTURE_MODEL/." "$dir/model/" ;;
  fix) exit 0 ;;
  T2) cat > "$dir/result.json" <<'JSON'
{"verdict":"deviates","summary":"deploy runs with if: always()","findings":[{"title":"deploy job runs when checks are skipped","message":"jobs.deploy uses if: always() and checks is skipped on workflow_dispatch, so a manual run deploys without checks.","level":"error","artifact":"release-pipeline/ci/deploy.yml","line":18,"cwe":["CWE-693"]}]}
JSON
  ;;
  *) echo '{"verdict":"conforms","summary":"ok","findings":[]}' > "$dir/result.json" ;;
esac
