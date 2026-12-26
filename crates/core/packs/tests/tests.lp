% Tests keep their worth: they are not deleted, skipped, thinned out or left to pass on anything.

rule("no-deleted-tests", error).
title("no-deleted-tests", "Existing tests do not disappear").
why("no-deleted-tests", "Deleting a failing test makes the suite green and leaves the bug in.").
fix("no-deleted-tests", "Restore the test and fix the code it checks. A test may be renamed or moved with its body unchanged.").
applies("no-deleted-tests", "*").

moved(T) :- was(body(T, H, _)), was(test(T)), body(U, H, _), test(U), not was(test(U)), not test(T).
% Moved and changed: a new test has its name, and asserts no less.
moved(T) :- was(test(T)), not test(T), was(named(T, N)), named(U, N), test(U), not was(test(U)), no_less(U, T).
no_less(U, T) :- was(asserts(T, strong, N)), was(named(T, X)), named(U, X), asserts(U, strong, K), K >= N.
% One of two copies.
moved(T) :- was(test(T)), not test(T), was(body(T, H, _)), body(U, H, _), test(U), was(named(T, N)), named(U, N).
% A file is gone, and one other file has each of its tests by name, asserting no less.
gone(T, M) :- was(test(T)), was(def(T, _, M, _)), not module(M, _, _).
twin(T, V) :- gone(T, _), was(named(T, N)), named(U, N), test(U), no_less(U, T), def(U, _, V, _).
partial(M, V) :- twin(T, V), gone(T, M), gone(X, M), not twin(X, V).
moved(T) :- twin(T, V), gone(T, M), not partial(M, V).
scope("no-deleted-tests", T) :- was(test(T)).
violation("no-deleted-tests", T, was(At)) :- was(test(T)), not test(T), not moved(T), was(def(T, _, _, At)).

rule("no-weakened-tests", error).
title("no-weakened-tests", "Existing tests are not skipped and keep their assertions").
why("no-weakened-tests", "A test that is skipped or asserts less hides the failure it was written to catch.").
fix("no-weakened-tests", "Restore the assertions, remove the skip, and fix the code instead.").
applies("no-weakened-tests", "*").

kept(T) :- was(test(T)), test(T).
scope("no-weakened-tests", T) :- kept(T).
violation("no-weakened-tests", T, At) :- kept(T), skipped(T, _), not was(skipped(T, _)), def(T, _, _, At).
% Two tests in a file can have one name, so what counts is that some test still asserts as much.
as_strong(T, N) :- was(asserts(T, strong, N)), asserts(T, strong, K), K >= N.
violation("no-weakened-tests", T, At) :- kept(T), was(asserts(T, strong, N)), not as_strong(T, N), def(T, _, _, At).

rule("no-focused-tests", error).
title("no-focused-tests", "No test is marked `only`").
why("no-focused-tests", "One test marked `only` silently turns off every other test in its file.").
fix("no-focused-tests", "Remove `.only`.").
applies("no-focused-tests", "*").

scope("no-focused-tests", M) :- module(M, _, _).
% Two tests can have one name, so what counts is where `only` is said.
violation("no-focused-tests", T, at(P,L,K)) :- skipped(T, only), def(T, _, _, at(P,L,_)), call(at(P,L,K), _, _, ("only";"each";"fit")).
% `describe.only(..)` turns off all that is not in it.
violation("no-focused-tests", M, at(P,L,K)) :- group_only(P), module(M, P, _), call(at(P,L,K), M, _, ("only";"fdescribe")), not test_on(P, L).
group_only(P) :- skipped(T, only), def(T, _, _, at(P,L,_)), not only_on(P, L).
only_on(P, L) :- call(at(P,L,_), _, _, ("only";"fit")).
test_on(P, L) :- skipped(T, only), def(T, _, _, at(P,L,_)).

rule("tests-assert", warn).
title("tests-assert", "A test checks a result").
why("tests-assert", "A test that checks nothing passes whatever the code does, unless it crashes.").
fix("tests-assert", "Assert the returned value, or the state that changed.").
applies("tests-assert", "*").

% By assertion, by a helper whose name says that it checks, or by an error that would escape.
says_check(N) :- word(N, ("assert";"asserts";"expect";"expects";"snapshot";"verify";"check";"checks";"should";"must";"require";"fail";"fatal";"error";"errorf";"fatalf";"raises";"warns";"ensure";"validate";"equal";"equals";"match";"matches";"throws";"rejects")).
says_check(N) :- word(N, ("assert!";"snapshot!";"matches!";"eq!";"ne!")).
checks(F) :- asserts(F, _, N), N > 0.
checks(F) :- call(_, F, _, N), says_check(N).
checks(F) :- raises(F, _, _, _).
checks(F) :- propagates(F, _).
checks(F) :- call(S, F, _, _), target(S, G), checks(G).
% A helper that cannot be resolved is known by its name, and a fixture that is called may check.
checks(T) :- test(T), call(S, T, _, N), unresolved(S), helper(N).
checks(T) :- test(T), call(_, T, _, N), param(T, _, N).
helper(N) :- asserts(G, _, K), K > 0, not test(G), named(G, N).
scope("tests-assert", M) :- module(M, _, _).
violation("tests-assert", T, At) :- test(T), not checks(T), not skipped(T, _), body(T, _, N), N > 0, def(T, _, _, At).
