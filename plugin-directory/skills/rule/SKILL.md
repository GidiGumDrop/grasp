---
description: Turn a convention into a grasp rule that is checked after every edit. Use when the user asks for a code rule, or says that you keep breaking the same convention, in a project with a .grasp directory.
argument-hint: "[the convention, in your own words]"
---

Write a grasp rule for this convention: $ARGUMENTS

If that is empty, take the convention from the conversation, or ask for it.

1. **Is it a rule about code?** grasp sees structure: imports, calls, names, decorators, types, sizes, tests and
   what a change adds or removes. It cannot judge wording, design or whether logic is correct. If the
   convention needs that, say so and suggest a line in CLAUDE.md instead. Run `grasp rules` to see
   whether a rule covers it already.

2. **Find the names.** Look at code that keeps the convention and code that breaks it, and run
   `grasp facts --path FILE` on both. Rules use the names shown there, such as `builtins.eval` for `eval`.

3. **Ask why it matters**, unless the user has said. The reason is shown with every finding. Do not make one up.

4. **Write it from a template if one fits.** Nothing is written unless the rule passes its good example and flags
   its bad one. Try it with `--dry-run` first.

   ```sh
   grasp rule new --template restricted-import --target redis --allow app.cache --why "REASON"
   grasp rule new --template restricted-call --target os.system --allow app.shell --why "REASON"
   grasp rule new --template naming --kind class --inherits app.db.Repository --ends-with Repository --why "REASON"
   grasp rule new --template required-decorator --kind function --within app.api --target app.auth.login --why "REASON"
   ```

   **Otherwise write it by hand.** Run `grasp facts` for everything a rule can ask about, and use a rule in `.grasp/`
   as the pattern. A rule has a title, a reason, a fix, the files it is for, and what breaks it:

   ```prolog
   rule("no-eval", error).
   title("no-eval", "Text is not run as code").
   why("no-eval", "Whoever controls the text controls the program.").
   fix("no-eval", "Parse the text, or choose from a table of functions.").
   applies("no-eval", "*").
   scope("no-eval", M) :- module(M, _, _).
   violation("no-eval", Owner, At) :- target(At, "builtins.eval"), call(At, Owner, _, _).
   ```

   Build the body with `grasp query 'BODY'` until it matches what it should and nothing else. Put at least one
   example each in `.grasp/fixtures/RULE/bad-CASE/` and `good-CASE/`.

5. **Test it.** Run `grasp test --rule RULE`, then `grasp check`. Read the code behind each finding. If one is not a real
   problem, narrow the rule and add that case as a good example.

6. **Report** the rule in one sentence, what it finds today, and what it cannot see. If existing code breaks
   it, ask whether to fix that code now. Accepting it with `grasp baseline` is the user's decision.
