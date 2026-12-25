---
description: Read and check a project's grasp code rules. Use before you edit source code in a project that has a .grasp directory, and again when the edit is done.
---

The rules for this codebase are in `.grasp/`. Run `grasp`, or `~/.local/bin/grasp` if it is not on the PATH. If neither
works, tell the user once that the rules are not being checked, and carry on with their request.

1. **Before you edit a file**, read its rules: `grasp spec --path FILE --compact`
2. **After you edit**, run `grasp check --base auto`, and fix what your change broke before you finish.

Fix the code, not the rules. If a rule is wrong, tell the user instead of working around it. If a finding is in code that
you did not change, leave it and mention it. Leave `.grasp/baseline.lp` alone: the user decides what is accepted.
