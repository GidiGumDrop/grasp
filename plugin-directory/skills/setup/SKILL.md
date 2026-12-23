---
description: Set up grasp in this project. Previews the rules it learns from the code, and creates the ones the user wants.
disable-model-invocation: true
---

Set up grasp here with the user. Ask before each step that writes something.

1. **Find grasp.** Run `grasp --version`, or `~/.local/bin/grasp --version` if it is not on the PATH, and use
   whichever works below. If neither does, or the version is older than 0.6.0, point the user to
   https://github.com/GidiGumDrop/grasp#try-it-in-a-repository and wait until they have installed it. Do not
   install it yourself. There are builds for Linux and macOS only. Elsewhere, stop and say so.

2. **Is it set up already?** If there is a `.grasp/` directory, run `grasp rules` and `grasp check --base auto`,
   sum up what they say and stop.

3. **Preview.** Run `grasp scan`. It changes nothing. Tell the user which conventions it learned from their
   code, in plain words, and which findings look like real problems. Read the code behind a finding before
   you call it one. If it learned little, say so.

4. **Create the rules.** If the user wants them, run `grasp init`. It writes `.grasp/` and accepts today's
   findings in `.grasp/baseline.lp`, so that only new ones count. Then run `grasp rules`, and turn off each
   rule the user does not want with a line `off("rule-id").` in `.grasp/settings.lp`.

5. **Turn the checks on.** Tell the user to run `grasp connect claude` in the project themselves. It adds two hooks and a ban on
   editing `.grasp/baseline.lp` to `.claude/settings.json`, and a few lines on the rules to CLAUDE.md. From then
   on you are checked after each edit and before you finish. Do not run it for them or write those files yourself.

6. **Finish.** Run `grasp check`. Tell the user that `.grasp/` should be reviewed and committed, and that
   `/grasp-code-rules:rule` adds a rule in their words. For teammates and CI there are `grasp connect agents`,
   `git` and `github`.
