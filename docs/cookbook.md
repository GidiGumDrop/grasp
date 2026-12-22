# grasp Rule Cookbook

Twenty self-contained, tested `.lp` rules covering architecture boundaries, security, data flow,
async safety, determinism, differential checks (`--base`), aggregates, fail-closed unknowns, and
spec-only advice.

Every recipe below is standalone: copy it into `.grasp/<name>.lp`, add `good-*` and `bad-*`
examples under `.grasp/fixtures/<rule-id>/`, and run `grasp lint` and `grasp test`. If your
project was initialized with `grasp init`, `_code.lp` already defines `code_file/1`, `own/2`, and
`own_call/2` (see [crates/core/packs/base/_code.lp](../crates/core/packs/base/_code.lp)).

For the full predicate reference, see [FACTS.md](../FACTS.md) and [docs/schema.md](schema.md).

## Index

| # | Rule | Languages | Key facts |
|---|---|---|---|
| 1 | [Enforce unidirectional layer boundaries](#1-enforce-unidirectional-layer-boundaries) | All | `within`, `imports`, `import_source` |
| 2 | [Isolate a third-party SDK behind one package](#2-isolate-a-third-party-sdk-behind-one-package) | All | `imports_package`, `within` |
| 3 | [Keep pure core/parser crates free of I/O](#3-keep-pure-coreparser-crates-free-of-io) | Rust | `within`, `imports`, `target` |
| 4 | [Require Go plugins to register in `func init()`](#4-require-go-plugins-to-register-in-func-init) | Go | `def`, `named`, `member`, `call` |
| 5 | [Prevent shell injection from dynamic commands](#5-prevent-shell-injection-from-dynamic-commands) | Python, TS | `target`, `arg` |
| 6 | [Ban unsafe deserialization (`pickle`, `yaml.load`)](#6-ban-unsafe-deserialization-pickle-yamlload) | Python | `target`, `arg` |
| 7 | [Block predictable randomness in secret functions](#7-block-predictable-randomness-in-secret-functions) | All | `target`, `named`, `word` |
| 8 | [Track untrusted HTTP input to `eval()` with `flow/3`](#8-track-untrusted-http-input-to-eval-with-flow3) | Python | `route`, `param`, `flow`, `dynamic` |
| 9 | [Fail on reachable CVEs from external facts](#9-fail-on-reachable-cves-from-external-facts) | All | `external`, `imports_package` |
| 10 | [Detect blocking calls inside `async` functions](#10-detect-blocking-calls-inside-async-functions) | Python, Rust | `async`, `call`, `target` |
| 11 | [Catch unawaited coroutines and promises](#11-catch-unawaited-coroutines-and-promises) | Python, TS | `discarded`, `async`, `awaited` |
| 12 | [Forbid storing `context.Context` in Go structs](#12-forbid-storing-contextcontext-in-go-structs) | Go | `field_type`, `def` |
| 13 | [Ban silently swallowed catch-all error handlers](#13-ban-silently-swallowed-catch-all-error-handlers) | Python, TS, Go | `catches`, `module` |
| 14 | [Forbid `.unwrap()` and `unsafe` in Rust libraries](#14-forbid-unwrap-and-unsafe-in-rust-libraries) | Rust | `call`, `arg`, `dynamic`, `segment` |
| 15 | [Prevent non-deterministic `HashMap` iteration](#15-prevent-non-deterministic-hashmap-iteration) | Rust | `call`, `target`, `segment` |
| 16 | [Block deleted tests while allowing moves/renames](#16-block-deleted-tests-while-allowing-movesrenames) | All (`--base`) | `was`, `test`, `body` |
| 17 | [Catch newly skipped or weakened tests](#17-catch-newly-skipped-or-weakened-tests) | All (`--base`) | `was`, `test`, `skipped`, `asserts` |
| 18 | [Ensure FastAPI routes never drop authentication](#18-ensure-fastapi-routes-never-drop-authentication) | Python (`--base`) | `route`, `was`, `ref`, `word` |
| 19 | [Cap parameter counts and flag duplicate functions](#19-cap-parameter-counts-and-flag-duplicate-functions) | All | `#count`, `param`, `body` |
| 20 | [Fail closed on `unknown` and pair prose `advice`](#20-fail-closed-on-unknown-and-pair-prose-advice) | All | `unknown`, `on_unknown`, `advice` |

---

## Architecture & Layer Boundaries

### 1. Enforce unidirectional layer boundaries

**When to use it:** Stop lower layers (`domain`, `core`, `engine`) from importing upper layers
(`api`, `ui`, `cli`). Mirrors `no-layer-inversion-engine` in `.grasp/architecture.lp`.

**Key facts:** `module/3`, `file/3`, `within/2`, `imports/4`, `import_source/3`.

```prolog
rule("no-domain-imports-api", error).
title("no-domain-imports-api", "Domain modules do not import the API layer").
why("no-domain-imports-api", "Depending upward on HTTP or UI handlers couples business logic to transport details and creates import cycles.").
fix("no-domain-imports-api", "Move shared types into domain or pass data in through function parameters.").
applies("no-domain-imports-api", "domain/*").

imported_mod(M, T, At) :- imports(M, T, At, _), module(T, _, _).
imported_mod(M, S, At) :- imports(M, T, At, _), not module(T, _, _), import_source(M, S, At).

in_domain(M) :- module(M, P, _), file(P, code, _), within(M, "domain").
scope("no-domain-imports-api", M) :- in_domain(M).
violation("no-domain-imports-api", (M, T), At) :-
    in_domain(M), imported_mod(M, T, At), within(T, "api").
```

**Why it works & how to adapt:**
- `imported_mod/3` normalizes both module imports (`import api.users`) and symbol imports
  (`from api.users import format_user`, where `import_source` holds `"api.users"`).
- `within(M, "domain")` matches `"domain"` and every submodule underneath it.
- To enforce a multi-tier matrix, add a `forbids(Lower, Upper)` table and join on
  `within(M, Lower), imported_mod(M, T, At), within(T, Upper)`.

---

### 2. Isolate a third-party SDK behind one package

**When to use it:** Keep external SDKs (Stripe, AWS, OpenAI, database drivers) wrapped behind one
adapter package so retries, auth, and upgrades live in one place.

**Key facts:** `imports_package/3`, `within/2`, `file/3`.

```prolog
rule("stripe-only-in-billing", error).
title("stripe-only-in-billing", "Only the billing package imports stripe").
why("stripe-only-in-billing", "Spreading SDK calls across the codebase makes retries, idempotency keys, and API upgrades impossible to audit.").
fix("stripe-only-in-billing", "Call a helper in billing instead of importing stripe directly.").
applies("stripe-only-in-billing", "*").

outside_billing(M, P) :- module(M, P, _), file(P, code, _), not within(M, "billing").
scope("stripe-only-in-billing", M) :- outside_billing(M, _).
violation("stripe-only-in-billing", M, At) :-
    outside_billing(M, _), imports_package(M, "stripe", At).
```

**Why it works & how to adapt:**
- `imports_package(M, Pkg, At)` normalizes subpath imports (`stripe/resources`, `lodash/get`,
  `requests.adapters`) to the package name.
- `file(P, code, _)` automatically excludes tests, examples, and generated files.
- To allow multiple adapter packages, write `not within(M, ("billing";"webhooks"))`.

---

### 3. Keep pure core/parser crates free of I/O

**When to use it:** Guarantee that parsers, planners, or rule engines never touch disk,
environment variables, subprocesses, sockets, or clocks. Mirrors `ir-is-pure` and `no-io-in-engine`
in `.grasp/architecture.lp`.

**Key facts:** `module/3`, `within/2`, `imports/4`, `import_source/3`, `call/4`, `target/2`.

```prolog
rule("no-io-in-core", error).
title("no-io-in-core", "Pure core crates perform no filesystem, env, process, or network I/O").
why("no-io-in-core", "Pure analysis and parsing code stays deterministic, cacheable, and testable in memory.").
fix("no-io-in-core", "Read files or environment variables in the CLI crate and pass the values in.").
applies("no-io-in-core", "crates/core_logic/*.rs").

pure_mod(M) :- module(M, P, rust), file(P, code, _), within(M, "core_logic").
impure_ns(("std.fs";"std.env";"std.process";"std.net";"std.time")).
impure_fn(("std.fs.read_to_string";"std.env.var";"std.process.Command.new";"std.time.SystemTime.now")).

scope("no-io-in-core", M) :- pure_mod(M).
violation("no-io-in-core", M, At) :- pure_mod(M), imports(M, T, At, _), impure_ns(T).
violation("no-io-in-core", M, At) :- pure_mod(M), import_source(M, T, At), impure_ns(T).
violation("no-io-in-core", O, S) :- call(S, O, _, _), target(S, T), impure_fn(T), def(O, _, M, _), pure_mod(M).
```

**Why it works & how to adapt:**
- Checking both `imports`/`import_source` and resolved `target/2` catches both `use std::fs;` and
  inline fully-qualified calls like `std::fs::read_to_string(...)`.
- In Rust, crate names in `within(M, ...)` use underscores (`Cargo.toml` `[lib] name`, or package
  name with `-` replaced by `_`).

---

### 4. Require Go plugins to register in `func init()`

**When to use it:** Enforce cross-file registration invariants in Go (such as Caddy modules,
database drivers, or CLI subcommands) where forgetting `init()` compiles cleanly but fails at
runtime.

**Key facts:** `module/3`, `def/4`, `named/2`, `member/2`, `call/4`.

```prolog
rule("plugin-registers-in-init", error).
title("plugin-registers-in-init", "Plugins must register inside func init() in the same package").
why("plugin-registers-in-init", "A type that implements PluginName() without calling registry.Register() compiles but is never discovered at runtime.").
fix("plugin-registers-in-init", "Add func init() { registry.Register(MyPlugin{}) } in the same Go package.").
applies("plugin-registers-in-init", "*.go").

is_plugin(M, Parent) :-
    module(M, P, go), file(P, code, _),
    def(F, method, M, _), named(F, "PluginName"), member(F, Parent).
pkg_registers(M) :-
    module(M, _, go), def(Init, function, M, _), named(Init, "init"),
    call(_, Init, _, "Register").

scope("plugin-registers-in-init", Parent) :- is_plugin(_, Parent).
violation("plugin-registers-in-init", Parent, At) :-
    is_plugin(M, Parent), def(Parent, _, M, At), not pkg_registers(M).
```

**Why it works & how to adapt:**
- In Go, all files in a directory share one module `M`, so `func init()` can live in another `.go`
  file in the same package and `pkg_registers(M)` still satisfies the rule.
- To verify the exact target function rather than bare name `"Register"`, join with
  `target(S, "example.com/registry.Register")`.

---

## Security & Data Flow

### 5. Prevent shell injection from dynamic commands

**When to use it:** Stop dynamic strings from reaching a shell in Python or Node/TypeScript.
Adapted from [crates/core/packs/security/security.lp](../crates/core/packs/security/security.lp).

**Key facts:** `target/2`, `arg/3`, `call/4`, `file/3`.

```prolog
rule("no-shell-injection", error).
title("no-shell-injection", "Shell commands are not built from dynamic values").
why("no-shell-injection", "A dynamic value containing `;`, `|`, or `$(...)` executes arbitrary commands when passed to a shell.").
fix("no-shell-injection", "Pass the executable and arguments as an array/list with shell disabled (e.g. subprocess.run([...]), execFileSync).").
applies("no-shell-injection", "*").

with_shell(("subprocess.run";"subprocess.call";"subprocess.check_call";"subprocess.check_output";"subprocess.Popen")).
always_shell(("os.system";"os.popen";"child_process.exec";"child_process.execSync")).
code_call(at(P, L, N), O) :- call(at(P, L, N), O, _, _), file(P, code, _).

scope("no-shell-injection", M) :- module(M, _, _).
violation("no-shell-injection", O, S) :-
    target(S, T), with_shell(T), arg(S, "shell", int(1)), not arg(S, 0, str(_)), code_call(S, O).
violation("no-shell-injection", O, S) :-
    target(S, T), always_shell(T), not arg(S, 0, str(_)), code_call(S, O).
```

**Why it works & how to adapt:**
- Booleans are represented as `int(1)` (`True`) and `int(0)` (`False`).
- `not arg(S, 0, str(_))` allows constant literal commands while flagging variables, f-strings,
  and concatenations.
- Node built-in modules normalize `node:child_process` and `child_process` to `child_process`.

---

### 6. Ban unsafe deserialization (`pickle`, `yaml.load`)

**When to use it:** Block Python deserializers that execute arbitrary code on untrusted input.
Adapted from [crates/core/packs/security/security.lp](../crates/core/packs/security/security.lp).

**Key facts:** `target/2`, `arg/3`, `call/4`.

```prolog
rule("no-unsafe-deserialization", error).
title("no-unsafe-deserialization", "Data is not loaded with formats that execute code").
why("no-unsafe-deserialization", "Unpickling untrusted bytes or calling yaml.load without SafeLoader executes arbitrary Python code.").
fix("no-unsafe-deserialization", "Use json.loads or yaml.safe_load instead.").
applies("no-unsafe-deserialization", "*.py").

unsafe_loader(("pickle.load";"pickle.loads";"marshal.load";"marshal.loads";"dill.load";"dill.loads";"yaml.unsafe_load";"yaml.full_load")).
code_call(at(P, L, N), O) :- call(at(P, L, N), O, _, _), file(P, code, _).

scope("no-unsafe-deserialization", M) :- module(M, _, python).
violation("no-unsafe-deserialization", O, S) :-
    target(S, T), unsafe_loader(T), code_call(S, O).
violation("no-unsafe-deserialization", O, S) :-
    target(S, "yaml.load"), not arg(S, "Loader", _), not arg(S, 1, _), code_call(S, O).
```

**Why it works & how to adapt:**
- Checking both `not arg(S, "Loader", _)` and `not arg(S, 1, _)` allows `yaml.load(text, Loader=SafeLoader)`
  and `yaml.load(text, SafeLoader)` while blocking bare `yaml.load(text)`.
- To reject `Loader=yaml.UnsafeLoader` explicitly, add a clause matching
  `arg(S, "Loader", ref("yaml.UnsafeLoader"))`.

---

### 7. Block predictable randomness in secret functions

**When to use it:** Catch non-cryptographic PRNGs (`random`, `Math.random`, `math/rand`) when used
for tokens, passwords, OTPs, or salts, without flagging harmless UI/shuffling code. Adapted from
[crates/core/packs/security/security.lp](../crates/core/packs/security/security.lp).

**Key facts:** `target/2`, `named/2`, `word/2`.

```prolog
rule("no-guessable-secrets", error).
title("no-guessable-secrets", "Tokens and secrets do not come from a predictable PRNG").
why("no-guessable-secrets", "Standard PRNGs like Python random, Math.random, and Go math/rand are predictable from a handful of outputs.").
fix("no-guessable-secrets", "Use secrets in Python, crypto.randomBytes in Node/TypeScript, or crypto/rand in Go.").
applies("no-guessable-secrets", "*").

guessable(("random.choice";"random.choices";"random.randint";"random.randrange";"random.random";"random.getrandbits")).
guessable(("Math.random";"math/rand.Intn";"math/rand.Int";"math/rand/v2.IntN";"math/rand/v2.N")).
secret_word(("token";"secret";"password";"passwd";"otp";"nonce";"csrf";"salt";"apikey")).
code_call(at(P, L, N), O) :- call(at(P, L, N), O, _, _), file(P, code, _).

scope("no-guessable-secrets", M) :- module(M, _, _).
violation("no-guessable-secrets", O, S) :-
    target(S, T), guessable(T), code_call(S, O),
    named(O, N), word(N, W), secret_word(W).
```

**Why it works & how to adapt:**
- `word(N, W)` automatically splits `snake_case` and `CamelCase` identifiers into lowercase tokens
  (`make_csrf_token` -> `"make"`, `"csrf"`, `"token"`), so one rule works across Python,
  TypeScript, and Go naming styles.
- Add domain-specific terms (e.g. `"session"`, `"jwt"`, `"reset"`) to `secret_word/1`.

---

### 8. Track untrusted HTTP input to `eval()` with `flow/3`

**When to use it:** Trace untrusted data from HTTP route parameters across local assignments and
helper function calls into a dangerous sink.

**Key facts:** `route/3`, `param/3`, `flow/3`, `dynamic/2`, `call/4`.

```prolog
rule("no-route-input-to-eval", error).
title("no-route-input-to-eval", "HTTP route parameters never flow into eval()").
why("no-route-input-to-eval", "Untrusted request input reaching eval() through helper functions gives callers remote code execution.").
fix("no-route-input-to-eval", "Parse input with a safe parser (json.loads, ast.literal_eval) or map against an explicit allowlist.").
applies("no-route-input-to-eval", "*.py").

tainted(local(F, P)) :- route(F, _, _), param(F, _, P).
tainted(To) :- tainted(From), flow(From, To, _).

scope("no-route-input-to-eval", F) :- route(F, _, _).
violation("no-route-input-to-eval", O, S) :-
    dynamic(S, eval), call(S, O, _, _), tainted(input(S, 0)).
```

**Why it works & how to adapt:**
- `flow/3` is extracted lazily only when a rule references it, so non-flow rules pay zero cost.
- The linker connects `input(At, K) -> param(G, K)` and `ret(G) -> result(At)` across resolved
  calls, making the single recursive clause `tainted(To) :- tainted(From), flow(From, To, _).`
  inter-procedural.
- Swap `dynamic(S, eval)` for `target(S, "sqlite3.Cursor.execute")` or another sink, and exclude
  sanitizers by guarding `not sanitized(From)`.

---

### 9. Fail on reachable CVEs from external facts

**When to use it:** Pair `grasp osv` (which converts OSV-Scanner, `cargo audit`, `pip-audit`, or
`npm audit` JSON into JSONL) with `imports_package/3` so builds fail only when vulnerable packages
are actually imported. Adapted from [crates/core/packs/cve/cve.lp](../crates/core/packs/cve/cve.lp).

**Key facts:** `external/2`, `imports_package/3`, `file/3`.

```prolog
external("vuln", 3).

rule("no-reachable-vuln", error).
title("no-reachable-vuln", "Vulnerable packages are not imported by application code").
why("no-reachable-vuln", "Advisory scanners report every lockfile entry; this rule fails only when your code actually imports the vulnerable package.").
fix("no-reachable-vuln", "Upgrade the package to a patched version or remove the import.").
applies("no-reachable-vuln", "*").

scope("no-reachable-vuln", M) :- module(M, _, _).
violation("no-reachable-vuln", (Pkg, Id, Severity), At) :-
    vuln(Pkg, Id, Severity), imports_package(M, Pkg, At), module(M, P, _), file(P, code, _).
```

**Why it works & how to adapt:**
- Run `grasp osv report.json --out .grasp/vulns.jsonl` and pass `--facts .grasp/vulns.jsonl` to
  `grasp check`.
- If `--facts` is missing or its `{"commit": "..."}` header does not match `HEAD`, `grasp check`
  exits `3` (undecided) instead of silently passing.
- Filter by severity by adding `Severity = ("high";"critical")` to the violation body.

---

## Async, Concurrency & Resource Safety

### 10. Detect blocking calls inside `async` functions

**When to use it:** Catch blocking I/O or `sleep` calls invoked from `async` functions, even when
buried several synchronous helpers deep. Adapted from
[crates/core/packs/async/async.lp](../crates/core/packs/async/async.lp).

**Key facts:** `async/1`, `call/4`, `target/2`, `def/4`.

```prolog
rule("no-blocking-in-async", error).
title("no-blocking-in-async", "Async functions do not block, directly or through helpers").
why("no-blocking-in-async", "Blocking calls stall the entire event loop for every concurrent request, even when hidden two helpers deep.").
fix("no-blocking-in-async", "Use an async equivalent (asyncio.sleep, httpx.AsyncClient) or offload via asyncio.to_thread / spawn_blocking.").
applies("no-blocking-in-async", "*.py").
applies("no-blocking-in-async", "*.rs").

blocks(("time.sleep";"std.thread.sleep";"requests.get";"requests.post";"subprocess.run")).
code_fn(F) :- def(F, (function;method), _, at(P, _, _)), file(P, code, _).

stalls(F, B) :- call(S, F, _, _), target(S, B), blocks(B).
stalls(F, B) :- call(S, F, _, _), target(S, G), stalls(G, B), not async(G).

scope("no-blocking-in-async", M) :- module(M, _, _).
violation("no-blocking-in-async", (F, B), S) :-
    async(F), code_fn(F), call(S, F, _, _), target(S, B), blocks(B).
violation("no-blocking-in-async", (F, B), S) :-
    async(F), code_fn(F), call(S, F, _, _), target(S, G), not async(G), stalls(G, B).
```

**Why it works & how to adapt:**
- `not async(G)` stops recursion at another `async` boundary so the violation is reported at the
  innermost `async` function that actually invokes the blocking helper.
- Add project-specific synchronous DB or HTTP clients (such as `psycopg2.connect` or
  `std.fs.read_to_string`) to `blocks/1`.

---

### 11. Catch unawaited coroutines and promises

**When to use it:** Flag calls to `async` functions whose returned coroutine or promise is
discarded without `await`. Adapted from
[crates/core/packs/async/async.lp](../crates/core/packs/async/async.lp).

**Key facts:** `discarded/1`, `target/2`, `async/1`, `awaited/1`.

```prolog
rule("no-missing-await", error).
title("no-missing-await", "Async function calls are awaited").
why("no-missing-await", "In Python an unawaited coroutine never runs; in TypeScript its rejection is dropped and subsequent code races ahead.").
fix("no-missing-await", "Await the call, or capture the task/promise and handle its errors explicitly.").
applies("no-missing-await", "*").

code_fn(F) :- def(F, (function;method), _, at(P, _, _)), file(P, code, _).
code_call(at(P, L, N), O) :- call(at(P, L, N), O, _, _), file(P, code, _).

scope("no-missing-await", M) :- module(M, _, _).
violation("no-missing-await", (F, G), S) :-
    discarded(S), target(S, G), async(G), not awaited(S), code_call(S, F), code_fn(F).
```

**Why it works & how to adapt:**
- `discarded(S)` is true only for standalone statement calls (or `_ = f()`), so intentional patterns
  like `task = asyncio.create_task(send_email(user))` or `return sendEmail(user)` are not flagged.
- Works identically across Python and TypeScript because both emit `async/1`, `discarded/1`, and
  `awaited/1`.

---

### 12. Forbid storing `context.Context` in Go structs

**When to use it:** Enforce Go's standard rule that `context.Context` is passed per call rather
than retained as a struct field. Adapted from
[crates/core/packs/go/go.lp](../crates/core/packs/go/go.lp).

**Key facts:** `field_type/3`, `def/4`, `module/3`.

```prolog
rule("no-context-in-struct", warn).
title("no-context-in-struct", "Pass context.Context as a parameter instead of storing it in a struct").
why("no-context-in-struct", "A stored context ties a long-lived struct to one request's cancellation and deadline.").
fix("no-context-in-struct", "Remove the context field and accept ctx context.Context as the first parameter on methods that need it.").
applies("no-context-in-struct", "*.go").

scope("no-context-in-struct", M) :- module(M, _, go).
violation("no-context-in-struct", S, at(P, L, N)) :-
    field_type(S, _, "context.Context"), def(S, struct, _, at(P, L, N)), file(P, code, _).
```

**Why it works & how to adapt:**
- `field_type(Struct, FieldName, Type)` resolves the imported type name (`"context.Context"`),
  regardless of what the field is named.
- The same pattern works for forbidding any forbidden field type in Python classes, Rust structs,
  or TypeScript classes (for example, storing a request-scoped DB session on a singleton service).

---

## Error Handling & Determinism

### 13. Ban silently swallowed catch-all error handlers

**When to use it:** Catch empty `except Exception: pass`, `catch {}`, or ignored Go errors while
still permitting handlers that log, re-raise, catch a narrow exception, or include an explanatory
comment. Adapted from [crates/core/packs/errors/errors.lp](../crates/core/packs/errors/errors.lp).

**Key facts:** `catches/4`, `module/3`, `file/3`.

```prolog
rule("no-swallowed-errors", error).
title("no-swallowed-errors", "Catch-all error handlers do not silently discard errors").
why("no-swallowed-errors", "Swallowing every exception hides the root cause so failures surface later with no stack trace.").
fix("no-swallowed-errors", "Catch a specific error type, log or re-raise it, or add a comment inside the handler explaining why ignoring it is safe.").
applies("no-swallowed-errors", "*").

catch_all(F, "builtins.Exception", python) :- catches(F, "builtins.Exception", _, _).
catch_all(F, "builtins.BaseException", python) :- catches(F, "builtins.BaseException", _, _).
catch_all(F, "any", (typescript;go)) :- catches(F, "any", _, _).

scope("no-swallowed-errors", M) :- module(M, _, _).
violation("no-swallowed-errors", F, at(P, L, N)) :-
    catches(F, E, at(P, L, N), swallows),
    catch_all(F, E, Lang), module(_, P, Lang), file(P, code, _).
```

**Why it works & how to adapt:**
- `catches/4` distinguishes `reraises`, `handles`, `explained` (empty handler with a comment), and
  `swallows` (empty handler with no comment).
- For stricter codebases (like `.grasp/safety.lp`'s `no-swallowed-err-arm`), match
  `(swallows;explained)` instead of `swallows` alone.

---

### 14. Forbid `.unwrap()` and `unsafe` in Rust libraries

**When to use it:** Keep Rust library crates panic-free and memory-safe while allowing `.unwrap()`
in tests and examples. Adapted from `.grasp/safety.lp`.

**Key facts:** `call/4`, `arg/3`, `dynamic/2`, `segment/2`.

```prolog
rule("no-unwrap-or-unsafe-in-lib", error).
title("no-unwrap-or-unsafe-in-lib", "Rust library code does not use .unwrap() or unsafe").
why("no-unwrap-or-unsafe-in-lib", "Library code processes untrusted input; panicking or bypassing borrow checks crashes callers.").
fix("no-unwrap-or-unsafe-in-lib", "Propagate errors with ?, handle None explicitly, and use safe Rust.").
applies("no-unwrap-or-unsafe-in-lib", "crates/*.rs").

rs_lib(M) :- module(M, P, rust), file(P, code, _), not segment(M, ("tests";"examples";"benches")).

scope("no-unwrap-or-unsafe-in-lib", M) :- rs_lib(M).
violation("no-unwrap-or-unsafe-in-lib", O, S) :-
    call(S, O, _, "unwrap"), not arg(S, _, _), def(O, _, M, _), rs_lib(M).
violation("no-unwrap-or-unsafe-in-lib", M, at(P, L, N)) :-
    rs_lib(M), module(M, P, rust), dynamic(at(P, L, N), unsafe).
```

**Why it works & how to adapt:**
- `not segment(M, ("tests";"examples";"benches"))` excludes inline `#[cfg(test)] mod tests { ... }`
  blocks as well as integration tests under `tests/`.
- `not arg(S, _, _)` distinguishes zero-arg `Result::unwrap()` / `Option::unwrap()` from custom
  methods that take arguments.
- Split this into two rules if you want separate severities or baselines for `unsafe` vs `.unwrap()`.

---

### 15. Prevent non-deterministic `HashMap` iteration

**When to use it:** Guarantee byte-for-byte reproducible outputs in Rust compilers, indexers, or
serializers by forbidding iteration over randomly seeded `std::collections::HashMap` and `HashSet`
while still allowing O(1) lookups. Adapted from `.grasp/determinism.lp`.

**Key facts:** `call/4`, `target/2`, `def/4`, `segment/2`.

```prolog
rule("no-hash-order", error).
title("no-hash-order", "Do not iterate std::collections::HashMap or HashSet").
why("no-hash-order", "std HashMap and HashSet use random per-process seeds, making iteration order non-deterministic across runs.").
fix("no-hash-order", "Use BTreeMap/BTreeSet when order matters, or collect and sort before iterating; HashMap lookups remain allowed.").
applies("no-hash-order", "crates/*.rs").

rs_lib(M) :- module(M, P, rust), file(P, code, _), not segment(M, ("tests";"examples";"benches")).
hash_iter(("std.collections.HashMap.iter";"std.collections.HashMap.keys";"std.collections.HashMap.values";"std.collections.HashMap.into_iter";"std.collections.HashSet.iter";"std.collections.HashSet.into_iter")).

scope("no-hash-order", M) :- rs_lib(M).
violation("no-hash-order", O, S) :-
    call(S, O, _, _), target(S, T), hash_iter(T), def(O, _, M, _), rs_lib(M).
```

**Why it works & how to adapt:**
- Because grasp resolves method targets from receiver types, `m.keys()` resolves to
  `std.collections.HashMap.keys`, while `m.get(k)` and `BTreeMap::keys` pass untouched.
- Add `std.collections.HashMap.drain` and `std.collections.HashMap.into_keys` for full coverage
  (see `.grasp/determinism.lp`).

---

## API & Test Integrity (`--base` Differential Rules)

Rules that reference `was(...)` compare the current tree against `--base REV` (for example
`grasp check --base origin/main`). Without `--base`, they report zero findings.

### 16. Block deleted tests while allowing moves/renames

**When to use it:** Stop agents or refactors from silently deleting failing tests, while permitting
clean renames and file moves. Adapted from
[crates/core/packs/tests/tests.lp](../crates/core/packs/tests/tests.lp).

**Key facts:** `was/1`, `test/1`, `body/3`, `def/4`.

```prolog
rule("no-deleted-tests", error).
title("no-deleted-tests", "Existing tests do not disappear").
why("no-deleted-tests", "Deleting a failing test makes CI green while leaving the regression in production.").
fix("no-deleted-tests", "Restore the test and fix the code under test. Renaming or moving a test with its body intact is allowed.").
applies("no-deleted-tests", "*").

moved(T) :-
    was(test(T)), not test(T),
    was(body(T, H, _)), body(U, H, _), test(U), not was(test(U)).

scope("no-deleted-tests", T) :- was(test(T)).
violation("no-deleted-tests", T, was(At)) :-
    was(test(T)), not test(T), not moved(T), was(def(T, _, _, At)).
```

**Why it works & how to adapt:**
- `body(T, H, Size)` hashes the normalized function body, so renaming `test_add` to `test_addition`
  keeps `H` identical and satisfies `moved(T)`.
- Passing `was(At)` as the third argument of `violation/3` tells grasp to quote the deleted test's
  line from the `--base` revision in its output.

---

### 17. Catch newly skipped or weakened tests

**When to use it:** Prevent failing tests from being silenced with `@pytest.mark.skip`, `#[ignore]`,
`test.skip`, or by deleting assertions. Adapted from
[crates/core/packs/tests/tests.lp](../crates/core/packs/tests/tests.lp).

**Key facts:** `was/1`, `test/1`, `skipped/2`, `asserts/3`.

```prolog
rule("no-weakened-tests", error).
title("no-weakened-tests", "Existing tests are not skipped and keep their assertions").
why("no-weakened-tests", "Adding skip/ignore or dropping assertions hides failures without fixing the bug.").
fix("no-weakened-tests", "Remove the skip marker, restore the assertions, and fix the implementation.").
applies("no-weakened-tests", "*").

kept(T) :- was(test(T)), test(T).
as_strong(T, N) :- was(asserts(T, strong, N)), asserts(T, strong, K), K >= N.

scope("no-weakened-tests", T) :- kept(T).
violation("no-weakened-tests", T, At) :-
    kept(T), skipped(T, _), not was(skipped(T, _)), def(T, _, _, At).
violation("no-weakened-tests", T, At) :-
    kept(T), was(asserts(T, strong, N)), not as_strong(T, N), def(T, _, _, At).
```

**Why it works & how to adapt:**
- Checking `not was(skipped(T, _))` avoids firing on tests that were already skipped in `--base`.
- `asserts(T, strong, N)` counts reachable value-checking assertions (such as `assert a == b`,
  `assert_eq!`, `expect(...).toEqual(...)`), including assertions inside helper functions called by
  the test.

---

### 18. Ensure FastAPI routes never drop authentication

**When to use it:** Catch accidental removal of authentication dependencies on existing HTTP
routes in pull requests. Adapted from
[crates/core/packs/fastapi/fastapi.lp](../crates/core/packs/fastapi/fastapi.lp).

**Key facts:** `route/3`, `was/1`, `param/3`, `ref/3`, `named/2`, `word/2`.

```prolog
rule("no-dropped-auth", error).
title("no-dropped-auth", "An HTTP route does not lose its authentication dependency").
why("no-dropped-auth", "Removing an auth dependency leaves an endpoint publicly accessible while happy-path tests still pass.").
fix("no-dropped-auth", "Restore the auth dependency, or accept the change in the baseline if the route is intentionally public.").
applies("no-dropped-auth", "*.py").

auth_word(("auth";"oauth";"authenticated";"login";"principal";"permission";"permissions";"current";"admin";"credentials")).
says_auth(N) :- word(N, W), auth_word(W).
was_auth(N) :- was(word(N, W)), auth_word(W).

guard(F, N) :- route(F, _, _), param(F, _, N), says_auth(N).
guard(F, N) :- route(F, _, _), ref(F, D, (param;decorator)), named(D, N), says_auth(N).
had_guard(F, N) :- was(route(F, _, _)), was(param(F, _, N)), was_auth(N).
had_guard(F, N) :- was(route(F, _, _)), was(ref(F, D, (param;decorator))), was(named(D, N)), was_auth(N).
still_guarded(F) :- guard(F, _).

scope("no-dropped-auth", F) :- was(route(F, _, _)).
violation("no-dropped-auth", (F, N), At) :-
    had_guard(F, N), route(F, _, _), not still_guarded(F), def(F, _, _, At).
```

**Why it works & how to adapt:**
- Using `was_auth(N)` over `was(word(N, W))` ensures the rule still fires even when a diff deletes
  both the route's `Depends(require_auth)` parameter and the `require_auth` helper definition.
- To also inherit guards declared on parent `APIRouter` / `include_router` calls, see the full
  router-propagation clauses in
  [crates/core/packs/fastapi/fastapi.lp](../crates/core/packs/fastapi/fastapi.lp).

---

## Code Quality, Aggregates, Unknowns & Advice

### 19. Cap parameter counts and flag duplicate functions

**When to use it:** Demonstrate two reusable Datalog idioms — body aggregates (`#count`) and
symmetric self-joins with deterministic tie-breaking (`F > G`). Adapted from `.grasp/quality.lp`
and [crates/core/packs/cleanup/cleanup.lp](../crates/core/packs/cleanup/cleanup.lp).

**Key facts:** `#count`, `param/3`, `body/3`, `def/4`.

```prolog
rule("no-too-many-params", warn).
title("no-too-many-params", "Functions take at most 5 parameters").
why("no-too-many-params", "Long positional parameter lists are hard to read and easy to call with swapped arguments.").
fix("no-too-many-params", "Group related parameters into a dataclass, struct, or options object.").
applies("no-too-many-params", "*").

own_fn(F, at(P, L, N)) :- def(F, (function;method), _, at(P, L, N)), file(P, code, _).
scope("no-too-many-params", F) :- own_fn(F, _).
violation("no-too-many-params", F, At) :-
    own_fn(F, At), #count{ I : param(F, I, _) } > 5.

rule("no-duplicate-functions", warn).
title("no-duplicate-functions", "The same non-trivial function is not copied twice").
why("no-duplicate-functions", "Bug fixes land in only one copy while the duplicate silently drifts.").
fix("no-duplicate-functions", "Call the existing function or extract it into a shared module.").
applies("no-duplicate-functions", "*").

sizable(F, H) :- body(F, H, N), N >= 6, own_fn(F, _).
scope("no-duplicate-functions", F) :- sizable(F, _).
violation("no-duplicate-functions", F, At) :-
    sizable(F, H), sizable(G, H), F > G, own_fn(F, At).
```

**Why it works & how to adapt:**
- In `#count{ I : param(F, I, _) } > 5`, `F` is bound outside the aggregate by `own_fn(F, At)`, so
  grasp groups parameter indices `I` per function `F`.
- In `no-duplicate-functions`, `F > G` reports each duplicate pair once instead of twice, and
  `N >= 6` ignores trivial one-liners.

---

### 20. Fail closed on `unknown` and pair prose `advice`

**When to use it:** High-assurance boundaries (payments, auth, crypto) where dynamic dispatch
should fail closed with exit code `3` instead of passing silently, paired with non-checkable prose
guidance that still appears in `grasp spec` before an agent edits.

**Key facts:** `unknown/3`, `on_unknown/2`, `dynamic/2`, `advice/1`.

```prolog
rule("no-unverified-payment-dispatch", error).
title("no-unverified-payment-dispatch", "Payment handlers do not use dynamic dispatch or raw eval").
why("no-unverified-payment-dispatch", "Dynamic calls prevent static verification of authorization and audit hooks in payment paths.").
fix("no-unverified-payment-dispatch", "Replace dynamic dispatch (getattr/eval) with an explicit match or dict of verified handlers.").
applies("no-unverified-payment-dispatch", "payments/*").
on_unknown("no-unverified-payment-dispatch", block).

in_payments(M) :- module(M, P, _), file(P, code, _), within(M, "payments").
scope("no-unverified-payment-dispatch", M) :- in_payments(M).
violation("no-unverified-payment-dispatch", O, S) :-
    dynamic(S, eval), call(S, O, _, _), def(O, _, M, _), in_payments(M).
unknown("no-unverified-payment-dispatch", O, S) :-
    dynamic(S, getattr), call(S, O, _, _), def(O, _, M, _), in_payments(M).

advice("payments-idempotency-key").
title("payments-idempotency-key", "Every mutating payment call uses a deterministic idempotency key").
why("payments-idempotency-key", "Retries after network timeouts must never double-charge a customer.").
fix("payments-idempotency-key", "Derive the idempotency key from the order ID and attempt sequence rather than a fresh UUID.").
applies("payments-idempotency-key", "payments/*").
```

**Why it works & how to adapt:**
- `on_unknown(Id, block)` turns any `unknown(Id, Subject, At)` match into exit code `3` (undecided).
  You can test unknown cases directly with `fixtures/<rule-id>/unknown-*/` directories in
  `grasp test`.
- `advice(Id).` is ignored by `grasp check` and shown by `grasp spec --path payments/charge.py`
  under *Not checked by grasp*, keeping judgement calls alongside checked rules without maintaining
  a separate prose checklist.

---

## Testing any recipe

1. Save the rule as `.grasp/<name>.lp`.
2. Add minimal fixtures under `.grasp/fixtures/<rule-id>/`:
   - `bad-<case>/...` — code that must trigger a violation
   - `good-<case>/...` — valid code that must pass
   - `unknown-<case>/...` — optional case for rules that emit `unknown/3`
   - For `--base` rules (recipes 16–18), put `base/` and `head/` subdirectories inside each case.
   - For `external(...)` rules (recipe 9), include a `facts.jsonl` file inside each case.
3. Run:

```bash
grasp lint
grasp test -v
```

When a rule does not match as expected, inspect the exact facts emitted for your fixture with
`grasp facts --path <file>` and see how the engine evaluates the rule with
`grasp explain <rule-id>`.
