% Code that should not exist, and code that has grown too big to read.

rule("no-dead-code", error).
title("no-dead-code", "Every function and class is used somewhere").
why("no-dead-code", "Code nothing calls still has to be read, tested and ported to every new language.").
fix("no-dead-code", "Delete it.").
applies("no-dead-code", "crates/*.rs").

% By name: one mention anywhere, even in a string, counts as a use.
candidate(S,N) :- lib_def(S,(function;method;class),_,_), named(S,N), not entry(S).
entry(S) :- named(S,"main").
% `*x` and `x.f()` call these, and never by name.
entry(S) :- unnamed(N,I), named(S,N), member(S,T), implements(T,I).
unnamed("deref","std.ops.Deref").
unnamed("deref_mut","std.ops.DerefMut").
scope("no-dead-code", S) :- candidate(S,_).
violation("no-dead-code", S, At) :- candidate(S,N), not mentioned(N), def(S,_,_,At).

rule("no-duplicate-functions", error).
title("no-duplicate-functions", "The same function body may not exist twice").
why("no-duplicate-functions", "The copy misses the next bug fix. Agents write one whenever they do not search first.").
fix("no-duplicate-functions", "Reuse the existing function, or move it to the lowest crate both callers may import.").
applies("no-duplicate-functions", "crates/*.rs").

% Size counts statements and calls, so trivial bodies may repeat.
sizable(F,H) :- body(F,H,N), N >= 6, def(F,_,M,_), lib(M).
sizable(F,H) :- body(F,H,N), N >= 6, def(F,_,M,_), test_module(M).
scope("no-duplicate-functions", F) :- sizable(F,_).
violation("no-duplicate-functions", F, At) :- sizable(F,H), sizable(G,H), F > G, def(F,_,_,At).

rule("function-size", error).
title("function-size", "A function stays small enough to read in one go").
why("function-size", "Long functions hide several jobs. They are where a change breaks something three screens away, and where agents duplicate instead of reuse.").
fix("function-size", "Split it into functions named after the jobs it does.").
applies("function-size", "crates/*.rs").

% Size counts statements and calls, not lines.
max_function_size(100).
scope("function-size", F) :- body(F,_,_), def(F,_,M,_), lib(M).
violation("function-size", F, At) :- body(F,_,N), max_function_size(X), N > X, def(F,_,M,At), lib(M).

rule("file-size", error).
title("file-size", "A source file stays under 500 lines").
why("file-size", "Files that grow with every feature become the place everything is added, and nobody can hold them in their head. Each language and stage gets its own module instead.").
fix("file-size", "Split it along a seam: one module per stage, language or job.").
applies("file-size", "crates/*.rs").

max_lines(500).
scope("file-size", M) :- lines(M,_), lib(M).
violation("file-size", M, at(P,1,0)) :- lines(M,N), max_lines(X), N > X, lib(M), module(M,P,_).

rule("no-too-many-params", warn).
title("no-too-many-params", "Library functions take at most 7 parameters").
why("no-too-many-params", "Functions with many positional parameters are hard to read and easy to call with swapped arguments.").
fix("no-too-many-params", "Group related parameters into a config or context struct.").
applies("no-too-many-params", "crates/*.rs").

max_params(7).
scope("no-too-many-params", F) :- body(F,_,_), def(F,_,M,_), lib(M).
violation("no-too-many-params", F, At) :-
    body(F,_,_), def(F,_,M,At), lib(M), max_params(X),
    #count{ I : param(F,I,_) } > X.
