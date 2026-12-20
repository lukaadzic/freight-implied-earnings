#!/bin/bash
# .claude/hooks/on-stop.sh

# Only do this in a cloud session
[ "$CLAUDE_CODE_REMOTE" = "true" ] || exit 0
cd "$CLAUDE_PROJECT_DIR" || exit 2
T="${TMPDIR:-/tmp}"

# Your checks pass, so Claude can stop
if bash scripts/check.sh > "$T/check.log" 2>&1 < /dev/null; then
  rm -f "$T/check.tries"; exit 0
fi

# Still failing after three tries, so let Claude stop
echo try >> "$T/check.tries"
if [ "$(wc -l < "$T/check.tries")" -gt 3 ]; then
  rm -f "$T/check.tries"
  echo '{"systemMessage": "scripts/check.sh is still failing after three tries"}'
  exit 0
fi

# Show Claude what failed, and send it back
echo "scripts/check.sh failed:" >&2
tail -n 80 "$T/check.log" | tail -c 8000 >&2
echo "If a check is wrong or you can't reach something, don't work around it. Say what's blocking you." >&2
echo "Checks failed"
exit 2
