rule("layers", error).
title("layers", "The parts that others are built on do not import those others").
why("layers", "One import in the wrong direction and the part can no longer be understood, tested or changed without everything above it.").
fix("layers", "Pass what is needed in from the caller, or move it down. If the new import is right, add a may_import fact in learned.lp.").
applies("layers", "*").

scope("layers", M) :- foundation(A), within(M, A).
may_reach(A, N) :- foundation(A), within(N, A).
may_reach(A, N) :- may_import(A, B), within(N, B).
violation("layers", (M, N), at(P,L,K)) :-
    foundation(A), within(M, A), import_source(M, N, at(P,L,K)), app(M, P), module(N, _, _), not may_reach(A, N).
