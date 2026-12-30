# @grasp-rules/cli

Zero-install wrapper for [grasp](https://github.com/GidiGumDrop/grasp), which finds the conventions
your code already follows and enforces them as tested rules for coding agents and CI.

```sh
npx @grasp-rules/cli scan
```

On first run, this package downloads the prebuilt `grasp` binary for your platform (macOS or Linux,
arm64 or x64) from the matching GitHub release, verifies its SHA-256 against `SHA256SUMS.txt`, and
caches it under `~/.cache/grasp-cli`.

Note: the unscoped `grasp` package on npm is an unrelated project. Always use `@grasp-rules/cli`,
Homebrew (`brew install GidiGumDrop/tap/grasp`), or the release installer from the repository.
