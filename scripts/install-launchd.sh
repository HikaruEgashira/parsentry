#!/bin/sh
# Serve the parsentry local screen on demand: copy the worker and the screen into
# $PARSENTRY_HOME/app, render launchd/*.plist.in with that path and this machine's tool
# paths into ~/Library/LaunchAgents and (re)load them. The services run from the copy, so
# this checkout can be moved or deleted; run the script again to install a newer build.
# launchd holds the port and starts `parsentry web-gate` on the first
# connection; it starts the screen and exits when idle, so idle costs no process.
# Scans it starts run detached with the harnesses on PATH.
#
#   scripts/install-launchd.sh            # build the worker, install and load
#   scripts/install-launchd.sh uninstall  # unload and remove
#
# PARSENTRY_ALLOWED_HOSTS (comma separated) declares hostnames that count as local
# next to loopback, e.g. a tailscale serve front-end name.
#
# Every agent run executes inside sandbox-runtime (srt); the script installs it when it is
# missing (nix, else npm) and checks it with a sandboxed command before loading anything.
#
# Overrides: PARSENTRY_BUN, PARSENTRY_BIN (the worker to copy; default: this checkout's release build),
# PARSENTRY_SRT, PARSENTRY_HOME, PARSENTRY_PORT (8766), PARSENTRY_LABEL_PREFIX (dev.parsentry).
set -eu
repo_root=$(cd "$(dirname "$0")/.." && pwd)
dest="$HOME/Library/LaunchAgents"
prefix=${PARSENTRY_LABEL_PREFIX:-dev.parsentry}
domain="gui/$(id -u)"
home=${PARSENTRY_HOME:-"$HOME/Library/Application Support/parsentry"}
app="$home/app"

unload() {
  launchctl bootout "$domain/$1" 2>/dev/null || true
  i=0; while launchctl print "$domain/$1" >/dev/null 2>&1 && [ $i -lt 30 ]; do sleep 1; i=$((i+1)); done
}

if [ "${1:-}" = uninstall ]; then
  for tmpl in "$repo_root"/launchd/*.plist.in; do
    label="$prefix.$(basename "$tmpl" .plist.in)"
    unload "$label"
    rm -f "$dest/$label.plist"
    echo "removed $label"
  done
  rm -rf "$app"
  exit 0
fi

need() { p=$(command -v "$1" 2>/dev/null) || { echo "install-launchd: $1 not found on PATH" >&2; exit 1; }; echo "$p"; }
bun=${PARSENTRY_BUN:-$(need bun)}
if [ -z "${PARSENTRY_BIN:-}" ]; then
  # Pin the output here: a target directory configured for the machine would move it.
  (cd "$repo_root" && CARGO_TARGET_DIR="$repo_root/target" cargo build --release --locked -q)
  bin="$repo_root/target/release/parsentry"
else
  bin=$PARSENTRY_BIN
fi
# The screen bundles Monaco from npm (web/bun.lock); build it now so the first visit does not.
(cd "$repo_root/web" && "$bun" install --frozen-lockfile --silent && "$bun" scripts/build.ts)
# The gate talks to the screen over $home/web.sock, and sun_path holds 104 bytes.
[ "${#home}" -lt 95 ] || { echo "install-launchd: PARSENTRY_HOME is too long for $home/web.sock" >&2; exit 1; }
port=${PARSENTRY_PORT:-8766}
mkdir -p "$dest" "$home/logs"
"$bin" setup >/dev/null || echo "install-launchd: warning: TLC is not ready (needs Java); scans will report Not Run" >&2

# The agent sandbox is required: without srt no scan starts an agent.
srt=${PARSENTRY_SRT:-$(command -v srt 2>/dev/null || true)}
if [ -z "$srt" ] && command -v nix >/dev/null 2>&1; then
  # A GC root under PARSENTRY_HOME keeps it; the user's nix profile is left alone.
  nix build --no-warn-dirty --out-link "$home/sandbox-runtime" nixpkgs#sandbox-runtime &&
    srt="$home/sandbox-runtime/bin/srt"
fi
if [ -z "$srt" ] && command -v npm >/dev/null 2>&1; then
  npm install -g @anthropic-ai/sandbox-runtime && srt=$(command -v srt 2>/dev/null || true)
fi
[ -n "$srt" ] && [ -x "$srt" ] || {
  echo "install-launchd: srt not found; install it with: npm install -g @anthropic-ai/sandbox-runtime" >&2; exit 1; }
smoke=$(mktemp -d)
printf '%s' '{"network":{"allowedDomains":[],"deniedDomains":[]},"filesystem":{"denyRead":[],"allowWrite":[],"denyWrite":[]}}' > "$smoke/settings.json"
if ! "$srt" --settings "$smoke/settings.json" -- /bin/sh -c 'exit 0'; then
  rm -rf "$smoke"; echo "install-launchd: srt at $srt cannot run a sandboxed command" >&2; exit 1
fi
rm -rf "$smoke"
echo "sandbox: srt $("$srt" --version) at $srt"

# launchd starts with a minimal PATH: carry the harnesses (claude, codex), java and git over.
path="$(dirname "$bun"):$app/bin:$(dirname "$srt")"
for t in claude codex java git pdftotext; do
  p=$(command -v "$t" 2>/dev/null) && path="$path:$(dirname "$p")"
done
path="$path:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"

# What the services run: the worker, and the screen with its prebuilt dist (the server
# rebuilds only when dist does not match these sources, so node_modules stays behind).
stage="$app.new"
rm -rf "$stage"
mkdir -p "$stage/bin" "$stage/web"
cp "$bin" "$stage/bin/parsentry"
(cd "$repo_root/web" && cp -R src scripts dist package.json bun.lock "$stage/web/")

for tmpl in "$repo_root"/launchd/*.plist.in; do
  unload "$prefix.$(basename "$tmpl" .plist.in)"
done
rm -rf "$app"
mv "$stage" "$app"

esc() { printf '%s' "$1" | sed -e 's/[&#\\]/\\&/g'; }
for tmpl in "$repo_root"/launchd/*.plist.in; do
  label="$prefix.$(basename "$tmpl" .plist.in)"
  out="$dest/$label.plist"
  sed -e "s#@LABEL@#$(esc "$label")#g" -e "s#@APP@#$(esc "$app")#g" \
    -e "s#@BUN@#$(esc "$bun")#g" -e "s#@PARSENTRY_BIN@#$(esc "$app/bin/parsentry")#g" \
    -e "s#@PARSENTRY_HOME@#$(esc "$home")#g" -e "s#@PORT@#$port#g" -e "s#@PARSENTRY_ALLOWED_HOSTS@#$(esc "${PARSENTRY_ALLOWED_HOSTS:-}")#g" \
    -e "s#@PATH@#$(esc "$path")#g" \
    "$tmpl" > "$out"
  plutil -lint "$out" >/dev/null
  launchctl bootstrap "$domain" "$out"
  echo "loaded $label -> $out"
done
echo "parsentry web: http://127.0.0.1:$port (logs: $home/logs)"
