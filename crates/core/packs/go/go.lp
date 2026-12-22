% Go.

rule("no-context-in-struct", warn).
title("no-context-in-struct", "A context is passed along, not stored in a struct").
why("no-context-in-struct", "A stored context outlives its request: work goes on after the client left, or stops for no visible reason.").
fix("no-context-in-struct", "Take ctx context.Context as the first parameter of each method that needs it.").
applies("no-context-in-struct", "*.go").

scope("no-context-in-struct", M) :- module(M, _, go).
violation("no-context-in-struct", S, at(P,L,N)) :- field_type(S, _, "context.Context"), def(S, struct, _, at(P,L,N)), code_file(P).
