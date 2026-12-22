# Your First Contribution in 5 Minutes

The fastest way to contribute to grasp is to write a tested `.lp` rule with `good-*` and `bad-*`
fixtures — no Rust required to get started. This walkthrough takes you from zero to a validated
rule and a ready-to-open pull request in about five minutes.

## Prerequisites (30 seconds)

Clone the repository, enable the pre-commit hook, and build the binary once:

```bash
git clone https://github.com/GidiGumDrop/grasp.git
cd grasp
git config core.hooksPath .githooks
cargo build --release --bin grasp
```

*(Need to inspect a rule before editing Rust later? Run `target/release/grasp spec --path <file>`.)*

---

## Step 1 — See what grasp extracts from code (1 minute)

Create a small sandbox directory outside your working tree (or in `/tmp/grasp-demo`) with a sample
file:

```bash
mkdir -p /tmp/grasp-demo/.grasp
cat <<'EOF' > /tmp/grasp-demo/app.py
def handle_request(user_id):
    print("debug:", user_id)
    return user_id
EOF
```

Ask grasp what facts it emits for `app.py`:

```bash
./target/release/grasp facts --path app.py /tmp/grasp-demo
```

You will see facts like:

```prolog
module("app","app.py",python).
def("app.handle_request",function,"app",at("app.py",1,0)).
call(at("app.py",2,1),"app.handle_request",body,"print").
target(at("app.py",2,1),"builtins.print").
arg(at("app.py",2,1),0,str("debug:")).
file("app.py",code,3).
```

Notice the two facts we need to catch bare `print()` calls in application code:
- `call(at(P, L, N), O, _, _)` — call site `at(P, L, N)` inside owner `O`
- `target(at(P, L, N), "builtins.print")` — resolved target of that call
- `file(P, code, _)` — excludes tests, examples, and generated files

See [FACTS.md](../FACTS.md) for every predicate grasp emits.

---

## Step 2 — Write the rule (1 minute)

Every grasp rule defines seven predicates: `rule/2`, `title/2`, `why/2`, `fix/2`, `applies/2`,
`scope/2` (what the rule inspects — empty means the rule is broken), and `violation/3`.

Save this as `/tmp/grasp-demo/.grasp/no_print.lp`:

```prolog
rule("no-print", warn).
title("no-print", "Application code uses a logger instead of print()").
why("no-print", "Bare print() calls bypass log levels, formatting, and structured telemetry.").
fix("no-print", "Replace print() with logging.getLogger(__name__).info(...).").
applies("no-print", "*.py").

scope("no-print", M) :- module(M, _, python).
violation("no-print", O, at(P, L, N)) :-
    call(at(P, L, N), O, _, _),
    target(at(P, L, N), "builtins.print"),
    file(P, code, _).
```

Check that the syntax and predicate names are valid:

```bash
./target/release/grasp lint /tmp/grasp-demo
# Valid: 1 file
```

---

## Step 3 — Add `bad-*` and `good-*` fixtures (1 minute)

`grasp test` requires at least one `bad-*` example (must fire a violation for this rule) and one
`good-*` example (must pass) under `fixtures/<rule-id>/`:

```bash
mkdir -p /tmp/grasp-demo/.grasp/fixtures/no-print/bad-bare-print
mkdir -p /tmp/grasp-demo/.grasp/fixtures/no-print/good-logger

cat <<'EOF' > /tmp/grasp-demo/.grasp/fixtures/no-print/bad-bare-print/app.py
def handle(x):
    print(x)
EOF

cat <<'EOF' > /tmp/grasp-demo/.grasp/fixtures/no-print/good-logger/app.py
import logging
log = logging.getLogger(__name__)
def handle(x):
    log.info(x)
EOF
```

Special fixture conventions to know for advanced rules:
- **Diff rules (`was(...)`)**: put `base/` and `head/` directories inside each `good-*` / `bad-*`
  case.
- **External facts (`external(...)`)**: place a `facts.jsonl` file inside the case directory.
- **Fail-closed rules (`unknown/3`)**: name the fixture directory `unknown-<case>/`.

---

## Step 4 — Validate with `test`, `check`, and `explain` (1 minute)

Run the fixture suite, check the sample file, and inspect the rule's explanation:

```bash
./target/release/grasp test -v /tmp/grasp-demo
```

```text
ok no-print/bad-bare-print
ok no-print/good-logger
Passed: 2 examples for 1 rule
```

```bash
./target/release/grasp check --no-server --no-cache /tmp/grasp-demo
```

```text
warning[no-print]: Application code uses a logger instead of print()
  app.py:2  print("debug:", user_id)
  fix: Replace print() with logging.getLogger(__name__).info(...).

Passed: 1 new warning
1 rule in 0.00s
```

```bash
./target/release/grasp explain --no-server no-print /tmp/grasp-demo
```

`grasp explain` prints the rule's metadata, logic, fixture path, and every finding in the repo —
handy for debugging why a rule matched or missed.

---

## Step 5 — Turn it into a PR in grasp (30 seconds)

Pick where your contribution belongs:

1. **Adding a rule to a built-in pack** (`crates/core/packs/<pack>/`):
   - Add the rule to `crates/core/packs/<pack>/<pack>.lp` (you can use `code_file/1`, `own/2`, and
     `own_call/2` from `crates/core/packs/base/_code.lp`).
   - Place fixtures under `crates/core/packs/<pack>/fixtures/<rule-id>/`.
   - If you created a brand-new pack, register it in `crates/core/src/packs.rs`.
   - Test your pack on a real codebase to verify a low false-positive rate.
2. **Adding a self-check rule for grasp itself** (`.grasp/`):
   - Add the rule to `.grasp/*.lp` and fixtures to `.grasp/fixtures/<rule-id>/`.
   - Add a planted violation in `crates/core/tests/self_check.rs`.

Run the full repository gate before committing:

```bash
scripts/gate
```

Once `scripts/gate` exits `0`, commit your changes and open a pull request!

## Where to go next

- [Rule Cookbook](cookbook.md) — 20 tested recipes across Python, Rust, TypeScript, and Go.
- [FACTS.md](../FACTS.md) — complete fact schema and Datalog syntax rules.
- [docs/schema.md](schema.md) — symbol naming, data flow, external facts, and cross-language model.
- [CONTRIBUTING.md](../CONTRIBUTING.md) — full contributor guide and PR checklist.
