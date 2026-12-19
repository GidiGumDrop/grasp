% Rules about change: was(Fact) is the same fact in the base revision.

rule("no-deleted-tests", error).
title("no-deleted-tests", "Existing tests may not disappear").
why("no-deleted-tests", "Deleting a failing test makes a suite green without fixing anything.").
fix("no-deleted-tests", "Restore the test and fix the code it exercises. Moving or renaming a test is fine as long as its body is unchanged.").
applies("no-deleted-tests", "tests/*.py").
moved(T) :- was(body(T,H,_)), was(test(T)), body(U,H,_), test(U), not was(test(U)), not test(T).
scope("no-deleted-tests", T) :- was(test(T)).
violation("no-deleted-tests", T, At) :- was(test(T)), not test(T), not moved(T), was(def(T,_,_,At)).

rule("no-weakened-tests", error).
title("no-weakened-tests", "Existing tests may not be skipped or lose assertions").
why("no-weakened-tests", "Skipping a test, removing an assertion, or replacing == with a truthiness check hides the failure it was written to catch.").
fix("no-weakened-tests", "Restore the original assertions and remove the skip. If the expected behavior really changed, say so and stop: a human must approve it.").
applies("no-weakened-tests", "tests/*.py").
skip_mark("pytest.mark.skip"). skip_mark("pytest.mark.skipif"). skip_mark("pytest.mark.xfail").
skip_mark("unittest.skip"). skip_mark("unittest.skipIf").
skip_call("pytest.skip"). skip_call("pytest.xfail").
skipped(T) :- decorated(T,K), skip_mark(K).
skipped(T) :- call(S,T,body,_), target(S,K), skip_call(K).
skipped(T) :- member(V,P), named(V,"pytestmark"), ref(V,K,header), skip_mark(K), def(T,_,P,_).
skipped(T) :- member(V,P), named(V,"pytestmark"), ref(V,K,header), skip_mark(K), member(T,P).
skipped(T) :- member(T,C), def(C,class,_,_), skipped(C).
was_skipped(T) :- was(decorated(T,K)), skip_mark(K).
was_skipped(T) :- was(call(S,T,body,_)), was(target(S,K)), skip_call(K).
was_skipped(T) :- was(member(V,P)), was(named(V,"pytestmark")), was(ref(V,K,header)), skip_mark(K), was(member(T,P)).
was_skipped(T) :- was(member(T,C)), was(def(C,class,_,_)), was_skipped(C).
kept(T) :- was(test(T)), test(T).
scope("no-weakened-tests", T) :- kept(T).
violation("no-weakened-tests", T, At) :- kept(T), skipped(T), not was_skipped(T), def(T,_,_,At).
violation("no-weakened-tests", T, At) :- kept(T), was(asserts(T,strong,N)), asserts(T,strong,K), K < N, def(T,_,_,At).
