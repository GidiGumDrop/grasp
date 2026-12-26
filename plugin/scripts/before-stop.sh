#!/bin/sh
# Before Claude finishes, checks the project's rules. grasp says nothing where there is no .grasp/.

# `grasp connect claude` has set up the same check in this project already.
if grep -q "grasp hook" "${CLAUDE_PROJECT_DIR:-.}/.claude/settings.json" 2>/dev/null; then exit 0; fi

if command -v grasp >/dev/null 2>&1; then exec grasp hook stop; fi
if [ -x ~/.local/bin/grasp ]; then exec ~/.local/bin/grasp hook stop; fi

# Not installed. session-start.sh has said so, if the project has rules.
exit 0
