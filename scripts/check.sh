#!/bin/bash
# Checks that must pass before a PR: rustfmt, clippy, cargo test, dashboard typecheck + build.
cd "$(dirname "$0")/.." || exit 1

failed=()
run() {
  echo "==> $1"
  if ! eval "$2"; then failed+=("$1"); fi
}

run "lint" "make lint"
run "test" "make test"

if command -v bun > /dev/null; then
  run "dashboard build" "(cd dashboard && { [ -d node_modules ] || bun install --frozen-lockfile; } && bun run build)"
else
  echo "==> dashboard build skipped: bun not installed"
fi

if [ ${#failed[@]} -gt 0 ]; then
  echo "FAILED: ${failed[*]}"
  exit 1
fi
echo "all checks passed"
