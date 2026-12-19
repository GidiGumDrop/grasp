% What a good test looks like here.

rule("tests-assert", error).
title("tests-assert", "Every test asserts something").
why("tests-assert", "A test without an assertion passes whatever the code does.").
fix("tests-assert", "Assert the returned value or the state that should have changed.").
applies("tests-assert", "tests/*.py").

asserting(F) :- asserts(F,_,N), N > 0.
asserting(F) :- call(S,F,_,_), target(S,G), asserting(G), asserts(G,_,_).
scope("tests-assert", T) :- suite_test(T).
violation("tests-assert", T, At) :- suite_test(T), not asserting(T), def(T,_,_,At).
suite_test(T) :- test(T), def(T,_,M,_), within(M,"tests").

rule("no-private-test-helpers", warn).
title("no-private-test-helpers", "Test modules use fixtures, not private helpers").
why("no-private-test-helpers", "Helpers like _create_order() re-create what fixtures already provide and drift apart.").
fix("no-private-test-helpers", "Use the existing fixtures (save_fixture, session, ...), or add a pytest fixture.").
applies("no-private-test-helpers", "tests/*.py").

test_module(M) :- test(T), def(T,_,M,_), within(M,"tests").
scope("no-private-test-helpers", M) :- test_module(M).
violation("no-private-test-helpers", F, At) :- def(F,function,M,At), member(F,M), named(F,N), private(N), test_module(M), not decorated(F,_).

rule("tests-in-classes", warn).
title("tests-in-classes", "Tests are grouped in classes").
why("tests-in-classes", "One class per method under test shows at a glance which cases exist.").
fix("tests-in-classes", "class TestCreate: with one test per scenario.").
applies("tests-in-classes", "tests/*.py").

scope("tests-in-classes", T) :- suite_test(T).
violation("tests-in-classes", T, At) :- suite_test(T), def(T,function,_,At).

rule("no-handmade-auth-subject", error).
title("no-handmade-auth-subject", "Tests get AuthSubject from the auth fixture").
why("no-handmade-auth-subject", "A hand-made subject has no scopes or session, so the test exercises a caller that cannot exist.").
fix("no-handmade-auth-subject", "@pytest.mark.auth(AuthSubjectFixture(subject=\"user\")) and take auth_subject: AuthSubject[User].").
applies("no-handmade-auth-subject", "tests/*.py").

scope("no-handmade-auth-subject", T) :- decorated(T,"pytest.mark.auth").
violation("no-handmade-auth-subject", O, S) :- call(S,O,_,_), target(S,"polar.auth.models.AuthSubject"), def(O,_,M,_), test_module(M).
