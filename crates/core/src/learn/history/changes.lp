% What `grasp learn --history` asks each commit: what code that stayed no longer calls, imports or
% leaves out, and what it does since. `was(..)` is the commit before.

code(P) :- file(P, code, _).
code_was(P) :- was(file(P, code, _)).

% Functions, and modules for what is outside of one, that were there before.
stayed(M, M, L) :- module(M, P, L), code(P), was(module(M, _, _)).
stayed(O, M, L) :- def(O, _, M, at(P, _, _)), module(M, P, L), code(P), was(def(O, _, _, _)).

% A call by what it resolves to, or by the global it is on, as in console.log.
api(At, T, "") :- target(At, T).
api(At, X, N) :- unresolved(At), on(At, X), call(At, _, _, N).
api_was(At, T, "") :- was(target(At, T)).
api_was(At, X, N) :- was(unresolved(At)), was(on(At, X)), was(call(At, _, _, N)).

calls(O, T, N) :- api(At, T, N), call(At, O, _, _).
called(O, T, N) :- api_was(At, T, N), was(call(At, O, _, _)).

% Code that only moved to another function of its module was not corrected.
part(O, M) :- def(O, _, M, _).
part(M, M) :- module(M, _, _).
brought(M, T, N) :- calls(O, T, N), part(O, M), not called(O, T, N).

% Nor was a call whose target cannot be told any more, or that is the same and resolves to
% something else since a type it depends on changed.
unclear(O, F) :- unresolved(At), call(At, O, _, F).
same(Was) :- was(call(Was, O, _, F)), was(on(Was, X)), call(At, O, _, F), on(At, X).

dropped(O, M, L, P, I, T, N) :-
    api_was(at(P, I, K), T, N), was(call(at(P, I, K), O, _, F)), code_was(P), stayed(O, M, L),
    not calls(O, T, N), not brought(M, T, N), not unclear(O, F),
    not same(at(P, I, K)).
gained(O, P, I, T, N) :-
    api(at(P, I, K), T, N), call(at(P, I, K), O, _, _), stayed(O, _, _), not called(O, T, N).
% Where what a function gained is written, if that is here.
written_in(T, M) :- gained(_, _, _, T, ""), def(T, _, M, _).
own_was(T) :- dropped(_, _, _, _, _, T, ""), was(def(T, _, _, _)).

imported(M, X) :- imports_package(M, X, _).
unimported(M, L, P, I, X) :-
    was(imports_package(M, X, at(P, I, _))), code_was(P), stayed(M, M, L), not imported(M, X).
import_gained(M, P, I, X, package) :-
    imports_package(M, X, at(P, I, _)), stayed(M, M, _), not was(imports_package(M, X, _)).
import_gained(M, P, I, X, module) :-
    import_source(M, X, at(P, I, _)), module(X, _, _), stayed(M, M, _), not was(import_source(M, X, _)).

% Calls that got an argument by name.
passed(O, T, A) :- was(arg(At, A, _)), was(target(At, T)), was(call(At, O, _, _)).
passes(O, P, I, T, A) :- arg(at(P, I, K), A, _), target(at(P, I, K), T), call(at(P, I, K), O, _, _).
completed(O, M, L, P, I, J, T, A) :-
    passes(O, P, J, T, A), stayed(O, M, L), called(O, T, ""), not passed(O, T, A),
    was(target(at(P, I, K), T)), was(call(at(P, I, K), O, _, _)), code_was(P).
