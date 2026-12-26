# grasp Local Rule Playground

An interactive local workbench for authoring, inspecting, testing, and exporting `grasp` `.lp` rules against the real `grasp` binary. Zero third-party dependencies: only Python 3's standard library and self-contained HTML/CSS/JS.

## Quick Start

```bash
python3 playground/server.py
```

Then open **http://127.0.0.1:8765/** in your browser.

### Options

```bash
python3 playground/server.py \
  --host 127.0.0.1 \
  --port 8765 \
  --grasp /path/to/grasp
```

- `--grasp PATH`: Explicit path to the `grasp` executable.
  Resolution order when omitted: `grasp` on `PATH`, then `<repo>/target/release/grasp`.
- `--host HOST`: Loopback interface to bind (`127.0.0.1`, `localhost`, or `::1`). Non-loopback addresses are rejected.
- `--port PORT`: TCP port (default `8765`; pass `0` to pick an ephemeral port).

## Features

- **Dual code editors** with synchronized line numbers, syntax highlighting, finding/error line markers, and quick fact insertion for Python, Rust, TypeScript, Go, Bash, and `.lp` rules.
- **Bad & Good fixture tabs** so you can author a violating snippet and a compliant snippet side by side.
- **Expected verdict bar** (`Fail`, `Pass`, `Warn`, `Any`) comparing `grasp check`'s real exit code and severity against your expectation.
- **Live Findings & Extracted Facts inspector** backed by `grasp check --format json` and `grasp facts --path`, with predicate filter chips, text search, line jump buttons, and one-click fact copying.
- **Real `grasp test` runner** that assembles an isolated `.grasp/` rule + fixture directory and runs `grasp test` on both your Good and Bad snippets before you export.
- **Working examples** across Python, Rust, TypeScript, Go, and Bash (`playground/examples.json`).
- **Share via URL fragment** (`#s=...`) — state is compressed and encoded entirely in the client-side hash fragment and never uploaded anywhere.
- **Export for contribution** — download individual files (`.lp`, `good-*`, `bad-*`) or a ready-to-extract `.zip` archive structured directly for `.grasp/`:

```text
.grasp/
├── <rule-id>.lp
└── fixtures/
    └── <rule-id>/
        ├── good-<good-slug>/<filename>
        └── bad-<bad-slug>/<filename>
```

## Keyboard Shortcuts

- `Ctrl+Enter` / `Cmd+Enter`: Run evaluation immediately
- `Tab` / `Shift+Tab` inside editors: Indent / outdent
- `Escape` inside editors: Exit editor focus (no keyboard trap)
- `Escape` in Export modal: Close dialog

## Security Model

The server is intentionally designed for local loopback use only:

- **Loopback-only binding**: Refuses non-loopback `--host` values.
- **Host & Origin enforcement**: Validates `Host` on every request and requires same-origin loopback `Origin` or `Referer` (plus `Sec-Fetch-Site` check) on every API call.
- **POST-only JSON API**: All `/api/*` routes reject non-`POST` methods (`405`) and non-`application/json` payloads (`415`).
- **No source execution**: Only the resolved `grasp` binary is invoked (`shell=False`, scrubbed environment, `--no-server --no-cache`). Snippets are parsed statically and never executed.
- **Isolated temporary directories**: Every request runs in a fresh `0700` `tempfile.TemporaryDirectory` that is removed immediately on completion.
- **Resource limits**: Request body capped at 128 KiB, snippets/rules capped at 64 KiB and 2,000 lines, `--max-memory-mb 256`, 5 s subprocess timeout, and max 4 concurrent `grasp` runs.
- **Strict response headers**: `Content-Security-Policy: default-src 'self' ...`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`.

## API Reference (POST-only)

| Endpoint | Purpose |
|---|---|
| `POST /api/meta` | Returns binary name, supported languages, and server limits. |
| `POST /api/evaluate` | Runs `grasp check --format json` and `grasp facts --path` in an isolated temp folder. |
| `POST /api/test-fixtures` | Runs `grasp test` against `.grasp/<rule-id>.lp` plus `good-*` and `bad-*` fixtures. |

## Smoke Tests

Run the stdlib smoke test suite (verifies binary resolution, security checks, limits, static assets, all 7 curated examples across Python/Rust/TypeScript/Go/Bash, facts extraction, invalid rule diagnostics, and `grasp test` fixture verification):

```bash
python3 -m unittest discover -s playground -p 'smoke_test.py' -v
```
