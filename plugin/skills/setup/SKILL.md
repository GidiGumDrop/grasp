---
description: Set up grasp in this project. Installs it if needed, previews the rules it learns from the code, and creates the ones the user wants.
disable-model-invocation: true
---

Set up grasp here with the user. Ask before each step that installs or writes something.

1. **Find grasp.** Run `grasp --version`, or `~/.local/bin/grasp --version` if it is not on the PATH, and use
   whichever works below. If neither does, or the version is older than 0.6.0, tell the user that this downloads the latest release from
   https://github.com/GidiGumDrop/grasp to `~/.local/bin` and checks its checksum, and ask before you run it:

   ```sh
   curl -fsSL https://raw.githubusercontent.com/GidiGumDrop/grasp/main/install.sh | sh
   ```

   There are builds for Linux and macOS only. Elsewhere, stop and say so.

2. **Is it set up already?** If there is a `.grasp/` directory, run `grasp rules` and `grasp check --base auto`,
   sum up what they say and stop.

3. **Preview.** Run `grasp scan`. It changes nothing. Tell the user which conventions it learned from their
   code, in plain words, and which findings look like real problems. Read the code behind a finding before
   you call it one. If it learned little, say so.

4. **Create the rules.** If the user wants them, run `grasp init`. It writes `.grasp/` and accepts today's
   findings in `.grasp/baseline.lp`, so that only new ones count. Then run `grasp rules`, and turn off each
   rule the user does not want with a line `off("rule-id").` in `.grasp/settings.lp`.

5. **Finish.** Run `grasp check`. Tell the user that you now get these rules before an edit and are checked after
   it, that `.grasp/` should be reviewed and committed, and that `/grasp:rule` adds a rule in their words. This
   plugin runs the checks, so do not run `grasp connect claude` as well. For teammates and CI there
   are `grasp connect agents`, `git` and `github`.
