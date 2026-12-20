#!/bin/bash
# Checks that must pass before a PR: ruff, pytest, dashboard typecheck + build.
cd "$(dirname "$0")/.." || exit 1

failed=()
run() {
  echo "==> $1"
  if ! eval "$2"; then failed+=("$1"); fi
}

uv sync --locked --quiet || { echo "uv sync failed"; exit 1; }

run "ruff check" "uv run ruff check ."
run "ruff format" "uv run ruff format --check ."
run "pytest" "uv run pytest -q"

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
