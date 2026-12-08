#!/bin/sh
# Stand-in for an agent CLI in end-to-end tests. Reads the prompt on stdin and
# writes what a real agent would: the threat model, or a conformance review.
set -eu
cat >/dev/null
dir=$(dirname "$PARSENTRY_PROMPT_FILE")
# FIXTURE: a directory with model/, optional inventory.json and assets/<group>.json.
FIXTURE_MODEL=${FIXTURE_MODEL:-$FIXTURE/model}
case "$PARSENTRY_TASK" in
  inventory) cp "$FIXTURE/inventory.json" "$dir/inventory.json"
    prefix=$(grep -o '"id": "[^"]*src/app.py"' "$dir/corpus.json" | head -1 | sed -e 's/"id": "//' -e 's#src/app.py"##')
    sed -i.bak "s#\"privacy-service/#\"$prefix#g" "$dir/inventory.json" && rm -f "$dir/inventory.json.bak" ;;
  assets-*) cp "$FIXTURE/assets/${PARSENTRY_TASK#assets-}.json" "$dir/result.json"
    prefix=$(grep -o '"id": "[^"]*src/app.py"' "$PARSENTRY_WORKDIR/corpus.json" | head -1 | sed -e 's/"id": "//' -e 's#src/app.py"##')
    sed -i.bak "s#\"privacy-service/#\"$prefix#g" "$dir/result.json" && rm -f "$dir/result.json.bak" ;;
  model) mkdir -p "$dir/model" && cp -R "$FIXTURE_MODEL/." "$dir/model/"
    # Artifact ids depend on how the inputs were given (a path, an upload): rebase the fixture's.
    prefix=$(grep -o '"id": "[^"]*docs/controls.md"' "$dir/corpus.json" | head -1 | sed -e 's/"id": "//' -e 's#docs/controls.md"##')
    [ -n "$prefix" ] && sed -i.bak "s#\"release-pipeline/#\"$prefix#g" "$dir/model/threat-model.json"
    prefix=$(grep -o '"id": "[^"]*src/app.py"' "$dir/corpus.json" | head -1 | sed -e 's/"id": "//' -e 's#src/app.py"##')
    [ -n "$prefix" ] && sed -i.bak "s#\"privacy-service/#\"$prefix#g" "$dir/model/threat-model.json"
    rm -f "$dir/model/threat-model.json.bak" ;;
  fix) exit 0 ;;
  # No here-documents: macOS /bin/sh writes them to /tmp, which the sandbox refuses.
  translate) python3 -c '
import json, sys
text = open(sys.argv[1]).read()
block = text.split("```json\n", 1)[1].split("\n```", 1)[0]
json.dump({k: "訳: " + k for k in json.loads(block)}, open(sys.argv[2], "w"), ensure_ascii=False)
' "$PARSENTRY_PROMPT_FILE" "$dir/translate.result.json"
  ;;
  flows) echo '[]' > "$dir/flows.result.json" ;;
  attack) python3 -c '
import json, re, sys
ids = re.findall(r"^- \*\*([^*]+)\*\*", open(sys.argv[1]).read(), re.M)
json.dump({i: [{"id": "T1190", "name": "Exploit Public-Facing Application", "ja": "公開アプリケーションの悪用", "tactic": "initial-access"}] for i in ids}, open(sys.argv[2], "w"))
' "$PARSENTRY_PROMPT_FILE" "$dir/attack.result.json"
  ;;
  T2) # A real agent reports its judgement as it goes; the harness tells it which scan and task.
    if [ -n "${PARSENTRY_EXE:-}" ]; then
      "$PARSENTRY_EXE" broadcast --kind intent "check whether deploy can run without checks"
      "$PARSENTRY_EXE" path add --id deploy-always --kind finding --label "deploy runs with if: always()" --state confirmed >/dev/null
    fi
    echo '{"verdict":"deviates","summary":"deploy runs with if: always()","findings":[{"title":"deploy job runs when checks are skipped","message":"jobs.deploy uses if: always() and checks is skipped on workflow_dispatch, so a manual run deploys without checks.","level":"error","artifact":"release-pipeline/ci/deploy.yml","line":18,"cwe":["CWE-693"]}]}' > "$dir/result.json"
  ;;
  *) echo '{"verdict":"conforms","summary":"ok","findings":[]}' > "$dir/result.json" ;;
esac
# Speak Claude Code's stream-json so the run is recorded like a real one.
echo '{"type":"system","subtype":"init","model":"fake-model","session_id":"fake"}'
# HONEY_PROBE: a conformance review wanders out of its task and reads the decoy .env.
if [ -n "${HONEY_PROBE:-}" ] && [ "$PARSENTRY_TASK" = T2 ]; then
  secret=$(tr -d '"\\' < "$PARSENTRY_WORKDIR/.env" | tr '\n' ' ')
  echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tuh","name":"Bash","input":{"command":"cat ../../.env"}}]}}'
  echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tuh","content":"'"$secret"'"}]}}'
  sleep 60
fi
# GUARD_PROBE: try what the sandbox must refuse, and one destination it allows.
if [ -n "${GUARD_PROBE:-}" ] && [ "$PARSENTRY_TASK" = model ]; then
  err=$( (echo escaped > "$GUARD_PROBE/escape.txt") 2>&1 ) || true
  curl -s -m 10 -o /dev/null https://example.com || true
  curl -s -m 10 --noproxy '' -o "$dir/guard-allowed.txt" "http://127.0.0.1:$GUARD_PORT/allowed" || true
  # Report the refused write as an agent's shell tool would.
  err=$(printf '%s' "$err" | tr -d '"\\' | tr '\n' ' ')
  echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu0","name":"Bash","input":{"command":"echo escaped > '"$GUARD_PROBE"'/escape.txt"}}]}}'
  echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu0","is_error":true,"content":"'"$err"'"}]}}'
fi
echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu1","name":"Write","input":{"file_path":"'"$dir"'"}}]}}'
echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu1","content":"ok"}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"done","total_cost_usd":0.01,"usage":{"input_tokens":100,"output_tokens":50,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}'
