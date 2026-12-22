% Memory safety, panic hygiene, error handling, and reachable advisories.

external("vuln", 3).

rule("no-unsafe", error).
title("no-unsafe", "Library code does not use unsafe blocks or unsafe functions").
why("no-unsafe", "grasp is pure Rust processing untrusted source trees. Avoiding unsafe eliminates memory-safety bugs across every input.").
fix("no-unsafe", "Replace the unsafe block or unsafe fn with safe Rust.").
applies("no-unsafe", "crates/*.rs").

scope("no-unsafe", M) :- rs_lib(M).
violation("no-unsafe", M, at(P,L,N)) :- rs_lib(M), module(M,P,rust), dynamic(at(P,L,N), unsafe).

rule("no-unwrap-in-lib", error).
title("no-unwrap-in-lib", "Library code does not call .unwrap()").
why("no-unwrap-in-lib", "Unchecked .unwrap() panics on unexpected user repositories instead of returning a diagnostic error.").
fix("no-unwrap-in-lib", "Propagate errors with ?, handle Option with if let / let ... else, or use .expect(\"invariant\") only when truly unreachable.").
applies("no-unwrap-in-lib", "crates/*.rs").

scope("no-unwrap-in-lib", M) :- rs_lib(M).
violation("no-unwrap-in-lib", O, S) :- call(S,O,_,"unwrap"), not arg(S,_,_), def(O,_,M,_), rs_lib(M).

rule("no-panic-in-lib", error).
title("no-panic-in-lib", "Library code does not call panic!, todo! or unimplemented!").
why("no-panic-in-lib", "Crashing the process on bad input or unfinished branches breaks hooks, MCP sessions and IDE servers.").
fix("no-panic-in-lib", "Return a Result or Option instead of calling panic!, todo! or unimplemented!.").
applies("no-panic-in-lib", "crates/*.rs").

bad_panic("std.panic"). bad_panic("std.todo"). bad_panic("std.unimplemented").
scope("no-panic-in-lib", M) :- rs_lib(M).
violation("no-panic-in-lib", O, S) :- call(S,O,_,_), target(S,T), bad_panic(T), def(O,_,M,_), rs_lib(M).

rule("no-swallowed-err-arm", error).
title("no-swallowed-err-arm", "Library code does not silently swallow Err arms in match").
why("no-swallowed-err-arm", "An empty Err(_) => {} arm hides real failures without propagating, handling or documenting why it is ignored.").
fix("no-swallowed-err-arm", "Return or log the error, or replace the match with an explicit let Ok(...) = ... when failure is genuinely optional.").
applies("no-swallowed-err-arm", "crates/*.rs").

scope("no-swallowed-err-arm", M) :- rs_lib(M).
violation("no-swallowed-err-arm", F, At) :- catches(F,_,At,(swallows;explained)), def(F,_,M,_), rs_lib(M).

rule("no-blocking-sleep-in-lib", error).
title("no-blocking-sleep-in-lib", "Library code does not call std::thread::sleep outside grasp_core.serve").
why("no-blocking-sleep-in-lib", "Sleeping in parsing, linking or rule evaluation slows every run and stalls edit hooks.").
fix("no-blocking-sleep-in-lib", "Remove the sleep from library code; polling belongs only in grasp_core.serve.").
applies("no-blocking-sleep-in-lib", "crates/*.rs").

sleep_restricted(M) :- rs_lib(M), M != "grasp_core.serve".
scope("no-blocking-sleep-in-lib", M) :- sleep_restricted(M).
violation("no-blocking-sleep-in-lib", O, S) :- call(S,O,_,_), target(S,"std.thread.sleep"), def(O,_,M,_), sleep_restricted(M).

rule("no-reachable-vuln", error).
title("no-reachable-vuln", "Do not import crates with known advisories").
why("no-reachable-vuln", "A lockfile warning matters when grasp code actually imports the vulnerable crate.").
fix("no-reachable-vuln", "Upgrade the dependency to a patched version or remove the import.").
applies("no-reachable-vuln", "crates/*.rs").

active_vuln(Pkg, Id, Sev) :- vuln(Pkg, Id, Sev).
scope("no-reachable-vuln", M) :- rs_lib(M).
violation("no-reachable-vuln", (Pkg, Id, Sev), At) :-
    active_vuln(Pkg, Id, Sev),
    imports(M, Pkg, At, _),
    rs_lib(M).
violation("no-reachable-vuln", (Pkg, Id, Sev), At) :-
    active_vuln(Pkg, Id, Sev),
    import_source(M, Pkg, At),
    rs_lib(M).
