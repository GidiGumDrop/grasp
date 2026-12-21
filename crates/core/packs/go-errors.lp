% Starter pack: go-errors
% Common Go reliability rules: no context.Context stored on structs, no swallowed errors.

rule("no-context-in-struct", error).
title("no-context-in-struct", "Do not store context.Context inside a struct").
why("no-context-in-struct", "Go contexts are request-scoped and should be passed explicitly as the first parameter.").
fix("no-context-in-struct", "Remove the context field and pass ctx context.Context to each method.").
applies("no-context-in-struct", "*.go").

scope("no-context-in-struct", S) :- def(S, struct, M, _), module(M, _, go).
violation("no-context-in-struct", (S, F), At) :-
    def(S, struct, M, At),
    module(M, _, go),
    field_type(S, F, "context.Context").

rule("no-swallowed-go-error", warn).
title("no-swallowed-go-error", "Do not leave `if err != nil` blocks empty").
why("no-swallowed-go-error", "Silently ignoring errors hides failures until much later in execution.").
fix("no-swallowed-go-error", "Return the error, wrap it with context, or explicitly handle it.").
applies("no-swallowed-go-error", "*.go").

scope("no-swallowed-go-error", F) :- def(F, (function;method), M, _), module(M, _, go).
violation("no-swallowed-go-error", O, At) :-
    catches(O, _, At, swallows),
    def(O, _, M, _),
    module(M, _, go).
