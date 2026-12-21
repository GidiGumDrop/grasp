% Starter pack: tests
% Guards against deleted tests, added skips, reduced assertions, and assert-less tests.

rule("no-deleted-tests", error).
title("no-deleted-tests", "Existing tests may not disappear").
why("no-deleted-tests", "Deleting a failing test makes a suite green without fixing the bug.").
fix("no-deleted-tests", "Restore the test and fix the code it checks.").
applies("no-deleted-tests", "*").

moved(T) :- was(body(T, H, _)), was(test(T)), body(U, H, _), test(U), not was(test(U)), not test(T).
scope("no-deleted-tests", T) :- was(test(T)).
violation("no-deleted-tests", T, At) :- was(test(T)), not test(T), not moved(T), was(def(T, _, _, At)).

rule("no-weakened-tests", error).
title("no-weakened-tests", "Existing tests may not be skipped or lose assertions").
why("no-weakened-tests", "Skipping a test or dropping assertions hides the failure it was written to catch.").
fix("no-weakened-tests", "Restore the original assertions and remove the skip mark.").
applies("no-weakened-tests", "*").

kept(T) :- was(test(T)), test(T).
scope("no-weakened-tests", T) :- kept(T).
violation("no-weakened-tests", T, At) :- kept(T), skipped(T, _), not was(skipped(T, _)), def(T, _, _, At).
violation("no-weakened-tests", T, At) :- kept(T), was(asserts(T, strong, N)), asserts(T, strong, K), K < N, def(T, _, _, At).

rule("tests-assert", error).
title("tests-assert", "Every test asserts something").
why("tests-assert", "A test with no assertion passes regardless of what the code does.").
fix("tests-assert", "Assert the returned value or the state that changed.").
applies("tests-assert", "*").

asserting(F) :- asserts(F, _, N), N > 0.
asserting(F) :- call(S, F, _, _), target(S, G), asserting(G), asserts(G, _, _).
scope("tests-assert", T) :- test(T).
violation("tests-assert", T, At) :- test(T), not asserting(T), def(T, _, _, At).
