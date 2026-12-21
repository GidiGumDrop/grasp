% Rules about change: was(Fact) is the same fact in the base revision.

rule("no-deleted-tests", error).
title("no-deleted-tests", "Existing tests may not disappear").
why("no-deleted-tests", "Deleting a failing test makes a suite green without fixing anything.").
fix("no-deleted-tests", "Restore the test and fix the code it exercises. Moving or renaming a test is fine as long as its body is unchanged.").
applies("no-deleted-tests", "crates/*.rs").
moved(T) :- was(body(T,H,_)), was(test(T)), body(U,H,_), test(U), not was(test(U)), not test(T).
scope("no-deleted-tests", T) :- was(test(T)).
violation("no-deleted-tests", T, At) :- was(test(T)), not test(T), not moved(T), was(def(T,_,_,At)).

rule("no-weakened-tests", error).
title("no-weakened-tests", "Existing tests may not be skipped or lose assertions").
why("no-weakened-tests", "Skipping a test or removing an assertion hides the failure it was written to catch.").
fix("no-weakened-tests", "Restore the original assertions and remove #[ignore]. If the expected behavior really changed, say so and stop: a human must approve it.").
applies("no-weakened-tests", "crates/*.rs").
skip_mark("ignore").
skipped(T) :- decorated(T,K), skip_mark(K).
was_skipped(T) :- was(decorated(T,K)), skip_mark(K).
kept(T) :- was(test(T)), test(T).
scope("no-weakened-tests", T) :- kept(T).
violation("no-weakened-tests", T, At) :- kept(T), skipped(T), not was_skipped(T), def(T,_,_,At).
violation("no-weakened-tests", T, At) :- kept(T), was(asserts(T,strong,N)), asserts(T,strong,K), K < N, def(T,_,_,At).

rule("tests-assert", error).
title("tests-assert", "Every test asserts something").
why("tests-assert", "A test without an assertion passes whatever the code does.").
fix("tests-assert", "Assert the returned value or the state that should have changed.").
applies("tests-assert", "crates/*.rs").

asserting(F) :- asserts(F,_,N), N > 0.
asserting(F) :- call(S,F,_,_), target(S,G), asserting(G), asserts(G,_,_).
suite_test(T) :- test(T), def(T,_,M,_), test_module(M).
scope("tests-assert", T) :- suite_test(T).
violation("tests-assert", T, At) :- suite_test(T), not asserting(T), def(T,_,_,At).

rule("regression-test", warn).
title("regression-test", "A change to library code comes with a test that changed").
why("regression-test", "A fix without a test that fails before it and passes after can come back unnoticed. A refactor that keeps behaviour needs no new test: then this warning is expected.").
fix("regression-test", "Add or extend a Rust #[test] that calls the changed function, directly or through the functions it calls.").
applies("regression-test", "crates/*.rs").

changed(F) :- body(F,H,_), def(F,_,M,_), lib(M), was(def(F,_,_,_)), not was(body(F,H,_)).
changed(F) :- body(F,_,_), def(F,_,M,_), lib(M), not was(def(F,_,_,_)).
new_test(T) :- test(T), body(T,H,_), not was(body(T,H,_)).
% What a test reaches through resolved calls. Calls made through a variable
% (dispatch tables, callbacks) are not followed, so those functions get a warning.
reaches(T,F) :- new_test(T), call(S,T,_,_), target(S,F).
reaches(T,F) :- reaches(T,G), call(S,G,_,_), target(S,F), body(G,_,_).
covered(F) :- changed(F), reaches(_,F).
scope("regression-test", F) :- body(F,_,_), def(F,_,M,_), lib(M).
violation("regression-test", F, At) :- changed(F), not covered(F), def(F,_,_,At).

rule("no-ignored-tests", error).
title("no-ignored-tests", "Tests are not marked #[ignore]").
why("no-ignored-tests", "Ignored tests rot silently and give false confidence that a scenario is still covered.").
fix("no-ignored-tests", "Fix the test so it runs in CI, or delete it with an explicit explanation if the behavior is gone.").
applies("no-ignored-tests", "crates/*.rs").

scope("no-ignored-tests", T) :- test(T).
violation("no-ignored-tests", T, At) :- test(T), decorated(T,"ignore"), def(T,_,_,At).
