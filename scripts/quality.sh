#!/bin/sh
# Local quality gate (Treewitness): run every check on a clean checkout of one
# commit and, only if all pass, record that commit's tree in
# .github/local-runs/quality for the Treewitness App to verify.
#
#   scripts/quality.sh            # check HEAD and write the record
#   scripts/quality.sh --check    # check only
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
cd "$repo"
if [ -n "$(git status --porcelain --untracked-files=no -- . ':!.github/local-runs')" ]; then
  echo "quality: commit or discard changes first; the record must describe a commit" >&2
  exit 1
fi
sha=$(git rev-parse HEAD)
work=$(mktemp -d)
trap 'git worktree remove --force "$work" >/dev/null 2>&1 || true' EXIT
git worktree add --detach -q "$work" "$sha"
cd "$work"
echo "quality: $sha"
cargo fmt --all --check
cargo clippy --locked --all-targets -q -- -D warnings
cargo build --locked -q
cargo run --locked -q -- setup >/dev/null
cargo test --locked -q
(cd web && bun install --frozen-lockfile --silent && PARSENTRY_BIN="$work/target/debug/parsentry" bun test --timeout 60000)
cd "$repo"
[ "${1:-}" = "--check" ] && exit 0
mkdir -p .github/local-runs
"${TREEWITNESS:-treewitness}" --revision "$sha" --output .github/local-runs/quality
echo "quality: recorded $(cat .github/local-runs/quality)"
