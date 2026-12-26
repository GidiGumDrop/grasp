# grasp: Code Rules

Claude reads your CLAUDE.md, agrees with it, and sometimes ignores it anyway.
[grasp](https://github.com/GidiGumDrop/grasp), an open source command line program, turns your project's conventions
into rules that Claude reads before an edit and checks its work against after it. This plugin sets that up with you and
writes new rules from your words. It works on Python, TypeScript, JavaScript, Rust, Go and Bash.

## Start

1. Install the `grasp` program (version 0.6.0 or later, on your PATH) on Linux or macOS. The
   [instructions](https://github.com/GidiGumDrop/grasp#try-it-in-a-repository) are in its repository. The plugin does
   not contain or install it.
2. In your project, type `/grasp-code-rules:setup`. It shows the conventions grasp learned from your code and creates the
   rules you want.
3. Work as usual. Claude reads the rules for a file before it edits it, and checks them when it is done.

## Examples

- `/grasp-code-rules:setup` in a project without rules previews what grasp learned and changes nothing until you agree.
- `/grasp-code-rules:rule only app/cache.py may import redis` writes that rule with an example that breaks it and one
  that keeps it, tests both and shows what it finds today.
- `/grasp-code-rules:rule every function in app/api needs the login decorator` does the same for a missing decorator.

## What it does on your computer

The plugin is three skills. It has no hooks, scripts or servers, and does not change your settings. The skills ask
Claude to run the `grasp` program you installed. It reads your code, keeps a cache, and writes rules to `.grasp/` in your
project when you agree. The checks run on your computer and send your code nowhere.

The skills ask Claude to check its work. They cannot force it to. For a check that nobody can skip, run grasp in CI.

grasp checks structure, not meaning. It can see that an endpoint calls the authentication function, not that the
function is right. Review the rules before you rely on them.

[Documentation](https://github.com/GidiGumDrop/grasp) · [Report a problem](https://github.com/GidiGumDrop/grasp/issues/new/choose) ·
Apache 2.0
