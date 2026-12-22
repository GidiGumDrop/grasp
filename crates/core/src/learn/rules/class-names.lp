rule("class-names", warn).
title("class-names", "Classes of one kind are named alike").
why("class-names", "The name is how people and tools find them, and all the others follow it.").
fix("class-names", "End the class's name as the other subclasses of its base do.").
applies("class-names", "*").

scope("class-names", C) :- base(C, B), ends_with(B, _).
violation("class-names", (C, W), at(P,L,K)) :-
    ends_with(B, W), base(C, B), def(C, class, M, at(P,L,K)), app(M, P), named(C, N), not last_word(N, W).
