% Code that should not exist.

rule("no-duplicate-functions", error).
title("no-duplicate-functions", "The same function body may not exist twice").
why("no-duplicate-functions", "The copy misses the next bug fix. Agents write one whenever they do not search first.").
fix("no-duplicate-functions", "Import the existing function, or move it to polar.kit if neither module should own it.").
applies("no-duplicate-functions", "polar/*.py").

% Size counts statements and calls, so trivial bodies may repeat.
% Versioned routes repeat a body on purpose: only their schemas differ.
sizable(F,H) :- body(F,H,N), N >= 6, app_def(F,_,_,_), not route(F,_), not named(F,"__init__").
scope("no-duplicate-functions", F) :- sizable(F,_).
violation("no-duplicate-functions", F, At) :- sizable(F,H), sizable(G,H), F > G, def(F,_,_,At).

rule("no-dead-code", error).
title("no-dead-code", "Every function and class is used somewhere").
why("no-dead-code", "Code nothing calls still has to be read, tested and migrated.").
fix("no-dead-code", "Delete it.").
applies("no-dead-code", "polar/*.py").

% By name: one mention anywhere, even in a string, counts as a use.
candidate(S,N) :- app_def(S,(function;method;class),_,_), named(S,N), not framework(S).
framework(S) :- decorated(S,_).
framework(S) :- call(_,S,decorator,_).
framework(S) :- member(S,C), outside_base(C).
framework(S) :- named(S,("__init__";"main")).
framework(S) :- special_method(S).
outside_base(C) :- base(C,B), not def(B,class,_,_), B != "typing.Protocol".
outside_base(C) :- base(C,B), outside_base(B), def(B,class,_,_).
special_method(S) :- named(S,N), split(N,_,""), def(S,method,_,_).
scope("no-dead-code", S) :- candidate(S,_).
violation("no-dead-code", S, At) :- candidate(S,N), not mentioned(N), def(S,_,_,At).
