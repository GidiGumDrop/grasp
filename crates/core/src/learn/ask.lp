% What `grasp init` asks a codebase, to write down the conventions its code already follows.
% `app` and `code_file` are those of the packs, `doing` that of the rules in rules/.

own_module(M, Lang) :- app(M, P), module(M, P, Lang).

inside(M, N) :- import_source(M, N, at(P,L,K)), app(M, P), own_module(N, _), M != N.
outside(M, Pkg) :- imports_package(M, Pkg, at(P,L,K)), app(M, P).
% Of these, the imports in Go, each with all of the name.
go_import(M, Pkg, N) :-
    imports_package(M, Pkg, at(P,L,K)), import_source(M, N, at(P,L,K)), app(M, P), module(M, P, go).
go_file(M, P) :- module(M, P, go).

derived(C, B, W, M) :- base(C, B), def(C, class, M, at(P,L,K)), app(M, P), named(C, N), last_word(N, W).

does(M, What) :- doing(What, at(P,L,K)), app(M, P).
