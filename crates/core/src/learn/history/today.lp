% What `grasp learn --history` asks the code as it is now.

code(P) :- file(P, code, _).
own(M) :- module(M, P, _), code(P).
defined(T) :- def(T, _, _, at(P, _, _)), code(P).
% A parameter that every call has to pass needs no rule.
required(F, A) :- param(F, _, A), not optional(F, A).

called_in(M, P, I, K, T, "") :- target(at(P, I, K), T), code(P), module(M, P, _).
called_in(M, P, I, K, X, N) :-
    unresolved(at(P, I, K)), on(at(P, I, K), X), call(at(P, I, K), _, _, N), code(P), module(M, P, _).
named_in(M, P, I, K, N) :- call(at(P, I, K), _, _, N), code(P), module(M, P, _).
imported_in(M, P, I, X) :- imports_package(M, X, at(P, I, _)), code(P), module(M, P, _).
