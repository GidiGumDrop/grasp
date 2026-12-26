#!/bin/sh
# Tells Claude where the project's rules are. What this prints is added to its context.
# A session can start below the directory that has them.
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
while [ ! -d .grasp ]; do
  [ "$(pwd -P)" != / ] || exit 0
  cd ..
done

if ! command -v grasp >/dev/null 2>&1 && ! [ -x ~/.local/bin/grasp ]; then
  echo "This project has code rules in .grasp/, but grasp is not installed, so nothing checks them."
  echo "Tell the user, and that /grasp:setup says how to install it."
  exit 0
fi

if ! command -v grasp >/dev/null 2>&1; then
  echo "grasp is not on the PATH. Run it as ~/.local/bin/grasp."
fi

# `grasp connect` has put instructions in the project.
if grep -q "<!-- grasp -->" AGENTS.md CLAUDE.md 2>/dev/null; then exit 0; fi

cat <<'TEXT'
The rules for this codebase are in .grasp/. grasp checks them after each edit and before you finish.
- Before you edit a file, read its rules: grasp spec --path FILE --compact
- Fix the code, not the rules. If a rule is wrong, tell the user instead of working around it.
- If a finding is in code that you did not change, do not fix it. Tell the user about it.
- Leave .grasp/baseline.lp alone: a human decides what is accepted.
TEXT
