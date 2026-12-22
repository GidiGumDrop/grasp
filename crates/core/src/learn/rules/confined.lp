scope("RULE", M) :- app(M, _).
violation("RULE", M, at(P,L,K)) :-
    doing("WHAT", at(P,L,K)), app(M, P), module(M, P, Lang), kept("WHAT", Lang), not may_do(M, "WHAT").
