% Errors are not lost.

rule("no-swallowed-errors", error).
title("no-swallowed-errors", "A handler for every error does not throw it away unseen").
why("no-swallowed-errors", "The failure still happened. It shows up later, somewhere else, with nothing to trace it by.").
fix("no-swallowed-errors", "Catch only the error you expect, handle or log it, or say in a comment inside the handler why nothing needs doing.").
applies("no-swallowed-errors", "*").

% Catching one named exception and moving on is a decision; catching everything is not.
everything(F, "builtins.Exception", python) :- catches(F, "builtins.Exception", _, _).
everything(F, "builtins.BaseException", python) :- catches(F, "builtins.BaseException", _, _).
everything(F, "any", (typescript;go)) :- catches(F, "any", _, _).
scope("no-swallowed-errors", M) :- module(M, _, _).
violation("no-swallowed-errors", F, at(P,L,N)) :- catches(F, E, at(P,L,N), swallows), everything(F, E, Lang), module(_, P, Lang), code_file(P).
