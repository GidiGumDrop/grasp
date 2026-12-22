# Security

## Report a vulnerability

Use the [private report form](https://github.com/GidiGumDrop/grasp/security/advisories/new). Only you
and the maintainers can read the report. Please do not open a public issue or pull request for it.

Say which version you used (`grasp --version`), what an attacker controls, and what they gain. A small
repository or rule that shows the problem helps most.

## Supported versions

Fixes go into the latest release. grasp is before 1.0, and older releases do not get separate fixes.

## What counts

grasp reads code and rules it did not write, so these are vulnerabilities:

- Checking a repository runs code from it, or reads or writes files outside it.
- `grasp pack` installs something other than what was pinned, writes outside the rules directory, or
  runs code from a pack.
- The installer or the GitHub action runs something other than the release that was asked for, or text
  from a repository injects workflow commands.
- Code in a pull request makes a check in CI pass by confusing grasp itself, for example through its
  cache or a file name.

A rule that misses a pattern is a [false negative](https://github.com/GidiGumDrop/grasp/issues/new/choose),
not a vulnerability. [What can it miss?](README.md#what-can-it-miss) describes the known limits.
