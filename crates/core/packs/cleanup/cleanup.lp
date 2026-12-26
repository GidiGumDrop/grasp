% What gets left behind: code nothing uses, second copies, and debugging aids.

rule("no-unused-functions", warn).
title("no-unused-functions", "Every function is used somewhere").
why("no-unused-functions", "Code nothing calls still has to be read, tested and kept working.").
fix("no-unused-functions", "Delete it. If something outside this repository calls it, accept it in the baseline.").
applies("no-unused-functions", "*").

% By name: one mention anywhere in code or in a string is a use.
called_by_name(("main";"init";"upgrade";"downgrade";"generateMetadata";"generateStaticParams";"loader";"action";"middleware")).
called_by_name(("GET";"POST";"PUT";"PATCH";"DELETE";"HEAD";"OPTIONS")).
found_by_prefix(F) :- named(F, N), word(N, ("fuzz";"pytest";"test";"benchmark";"example";"derive")).
candidate(F, N) :- own(F, _), def(F, function, _, _), named(F, N).
candidate(F, N) :- own(F, _), def(F, method, M, _), module(M, _, python), member(F, C), not base(C, _), named(F, N).
% What a library offers to others.
offered(F) :- def(F, function, M, _), module(M, _, go), visibility(F, public).
offered(F) :- def(F, function, M, _), reexports(_, M, _).
offered(F) :- reexports(_, F, _).
% Only a script that starts one of its own functions is a program, whose functions are its own
% business. Others are there to be sourced, and then a function can have a name put together
% anywhere. So can those of a program that sources files it only finds when it runs.
offered(F) :- def(F, function, M, _), module(M, _, bash), not program(M).
offered(F) :- def(F, function, M, _), module(M, P, bash), dynamic(at(P,L,N), dynamic_import).
program(M) :- call(S, M, _, _), target(S, F), def(F, function, M, _), module(M, _, bash).
scope("no-unused-functions", M) :- module(M, _, _).
% The split leaves out `__iter__` and the like, which Python itself calls.
violation("no-unused-functions", F, At) :-
    candidate(F, N), not mentioned(N), not decorated(F, _), not called_by_name(N),
    not found_by_prefix(F), not split(N, _, ""), not offered(F), own(F, At).

rule("no-duplicate-functions", warn).
title("no-duplicate-functions", "The same function is not written twice").
why("no-duplicate-functions", "The next fix reaches only one of the copies.").
fix("no-duplicate-functions", "Call the function that is there, or move it to where both callers can reach it.").
applies("no-duplicate-functions", "*").

sizable(F, H) :- body(F, H, N), N >= 10, own(F, _).
scope("no-duplicate-functions", M) :- module(M, _, _).
violation("no-duplicate-functions", F, At) :- sizable(F, H), sizable(G, H), F > G, own(F, At).

rule("no-debug-leftovers", error).
title("no-debug-leftovers", "Breakpoints and placeholders are not committed").
why("no-debug-leftovers", "A breakpoint hangs the program where nobody is watching, and a todo!() crashes it.").
fix("no-debug-leftovers", "Remove it, or write the missing code.").
applies("no-debug-leftovers", "*").

leftover_call(("pdb.set_trace";"ipdb.set_trace";"builtins.breakpoint")).
scope("no-debug-leftovers", M) :- module(M, _, _).
violation("no-debug-leftovers", O, S) :- target(S, T), leftover_call(T), own_call(S, O).
violation("no-debug-leftovers", O, S) :- call(S, O, _, ("dbg!";"todo!";"breakpoint")), own_call(S, O).
