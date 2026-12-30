# Packaging and release channels

Release artifacts for macOS (`aarch64`, `x86_64`) and Linux (`x86_64`, `aarch64`, manylinux 2.28)
are built and published with `SHA256SUMS.txt` by [.github/workflows/release.yml](../.github/workflows/release.yml)
when a `v*` tag is pushed on `main`.

## Homebrew tap (`GidiGumDrop/homebrew-tap`)

The `homebrew` job in `.github/workflows/release.yml` renders `Formula/grasp.rb` from
`SHA256SUMS.txt` via [scripts/render_homebrew_formula.py](../scripts/render_homebrew_formula.py)
and uploads it as a workflow artifact.

When the repository secret `HOMEBREW_TAP_TOKEN` (a token with `contents: write` on
`GidiGumDrop/homebrew-tap`) is configured, the job also commits and pushes `Formula/grasp.rb`
automatically, enabling:

```sh
brew install GidiGumDrop/tap/grasp
```

## Zero-install npm wrapper (`@grasp-code/cli`)

[packaging/npm/](npm/) holds the zero-dependency `@grasp-code/cli` package so developers can run
`npx @grasp-code/cli scan` without installing into `~/.local/bin`. On first run, the wrapper
downloads the matching release tarball, verifies its SHA-256 against `SHA256SUMS.txt`, caches the
binary under `~/.cache/grasp-cli`, and forwards all arguments and exit codes.

The `publish-npm` job publishes `@grasp-code/cli` with provenance after the GitHub Release
succeeds. It uses `NPM_TOKEN` when configured (for the initial publish), and falls back to npm
**Trusted Publishing (OIDC)** once `NPM_TOKEN` is removed and `GidiGumDrop/grasp` (`release.yml`)
is added as a Trusted Publisher in the package's npm settings. Keep `packaging/npm/package.json`'s
`version` equal to `Cargo.toml` (enforced by CI and the `verify` release job).
