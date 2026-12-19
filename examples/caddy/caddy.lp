% Rules derived from caddyserver/caddy's AGENTS.md.

exclude("caddytest/*").

test_path(P) :- test(T), def(T, _, _, at(P, _, _)).
go_prod(F, M, at(P, L, N)) :- def(F, (function;method), M, at(P, L, N)), module(M, _, go), not test_path(P), not generated(M).

rule("no-panic", error).
title("no-panic", "Do not panic for normal error handling").
why("no-panic", "AGENTS.md (Go Idioms): use error returns for normal error handling instead of panic.").
fix("no-panic", "Return an error value instead of calling panic().").
applies("no-panic", "*.go").
scope("no-panic", F) :- go_prod(F, _, _).
violation("no-panic", F, At) :- go_prod(F, M, _), not within(M, "github.com/caddyserver/caddy/v2/cmd"), raises(F, "panic", At, _), not named(F, ("init";"main")).

rule("no-context-in-struct", error).
title("no-context-in-struct", "Do not store caddy.Context or context.Context in structs").
why("no-context-in-struct", "AGENTS.md (Caddy Patterns): use caddy.Context for accessing apps/modules and logging; don't store contexts in structs.").
fix("no-context-in-struct", "Pass ctx as a parameter instead of storing it on the struct.").
applies("no-context-in-struct", "*.go").
scope("no-context-in-struct", S) :- def(S, struct, M, at(P, _, _)), module(M, _, go), not test_path(P), not generated(M).
violation("no-context-in-struct", S, at(P, L, N)) :- def(S, struct, M, at(P, L, N)), module(M, _, go), not test_path(P), not generated(M), field_type(S, _, ("caddy.Context";"context.Context")).

rule("no-swallowed-error", warn).
title("no-swallowed-error", "Do not silently swallow errors in empty if err != nil blocks").
why("no-swallowed-error", "AGENTS.md (Go Idioms): handle errors explicitly or return early.").
fix("no-swallowed-error", "Return the error, wrap it with context, or log it instead of leaving the block empty.").
applies("no-swallowed-error", "*.go").
scope("no-swallowed-error", F) :- go_prod(F, _, _).
violation("no-swallowed-error", F, At) :- go_prod(F, _, _), catches(F, _, At, swallows).

rule("module-registers-in-init", error).
title("module-registers-in-init", "Caddy modules must be registered with caddy.RegisterModule in init()").
why("module-registers-in-init", "AGENTS.md (Caddy Patterns): everything is a module registered via caddy.RegisterModule() inside func init().").
fix("module-registers-in-init", "Add func init() { caddy.RegisterModule(MyModule{}) } in the same package.").
applies("module-registers-in-init", "*.go").
is_caddy_module(M, Parent) :- module(M, _, go), not generated(M), def(F, method, M, at(P, _, _)), not test_path(P), named(F, "CaddyModule"), member(F, Parent).
pkg_registers(M) :- module(M, _, go), def(Init, function, M, _), named(Init, "init"), call(_, Init, _, "RegisterModule").
scope("module-registers-in-init", Parent) :- is_caddy_module(_, Parent).
violation("module-registers-in-init", Parent, At) :- is_caddy_module(M, Parent), def(Parent, _, M, At), not pkg_registers(M).

rule("no-global-log", warn).
title("no-global-log", "Use ctx.Logger() instead of the standard library log package").
why("no-global-log", "AGENTS.md (Caddy Patterns): use the module-scoped structured logger from ctx.Logger().").
fix("no-global-log", "Store ctx.Logger() during Provision() and log through it instead of log.Print*/log.Fatal*/log.Panic*.").
applies("no-global-log", "*.go").
bad_log("log.Print"). bad_log("log.Printf"). bad_log("log.Println").
bad_log("log.Fatal"). bad_log("log.Fatalf"). bad_log("log.Fatalln").
bad_log("log.Panic"). bad_log("log.Panicf"). bad_log("log.Panicln").
global_log_call(At, F) :- call(At, F, _, _), target(At, T), bad_log(T).
scope("no-global-log", F) :- go_prod(F, M, _), not within(M, "github.com/caddyserver/caddy/v2/cmd").
violation("no-global-log", F, At) :- go_prod(F, M, _), not within(M, "github.com/caddyserver/caddy/v2/cmd"), global_log_call(At, F).

rule("caddy-tests-check", warn).
title("caddy-tests-check", "Tests should assert or report failures").
why("caddy-tests-check", "AGENTS.md (Testing Conventions / Quality Gates): tests must verify expected results and errors.").
fix("caddy-tests-check", "Call t.Error/t.Errorf/t.Fatal/t.Fatalf (or a test assertion helper) to verify behavior.").
applies("caddy-tests-check", "*_test.go").
asserting(F) :- asserts(F, _, N), N > 0.
asserting(F) :- call(At, F, _, _), target(At, G), asserting(G).
scope("caddy-tests-check", T) :- test(T), def(T, _, M, _), module(M, _, go).
violation("caddy-tests-check", T, At) :- test(T), def(T, _, M, At), module(M, _, go), not asserting(T), not named(T, "TestMain").

rule("no-module-skipped", warn).
title("no-module-skipped", "Skipped tests do not verify behavior").
why("no-module-skipped", "AGENTS.md (Quality Gates): go test -race -short ./... must pass without hiding failures.").
fix("no-module-skipped", "Remove t.Skip unless guarded for an unsupported platform or integration environment.").
applies("no-module-skipped", "*_test.go").
scope("no-module-skipped", T) :- test(T), def(T, _, M, _), module(M, _, go).
violation("no-module-skipped", T, At) :- test(T), def(T, _, M, At), module(M, _, go), skipped(T, _).
