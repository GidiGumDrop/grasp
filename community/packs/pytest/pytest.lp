% pytest: specific exception checks and deterministic tests without wall-clock sleeps.

rule("pytest-no-broad-raises", error).
title("pytest-no-broad-raises", "pytest.raises names a specific exception or matches its message").
why("pytest-no-broad-raises", "pytest.raises(Exception) without match= also passes on accidental TypeError or AttributeError bugs inside the tested code.").
fix("pytest-no-broad-raises", "Pass a specific exception class (such as ValueError) or add match=\"...\" to verify the expected error.").
applies("pytest-no-broad-raises", "*test*.py").

pytest_broad_exc(ref(("builtins.Exception";"builtins.BaseException"))).
pytest_checked_exc(S) :- flow(result(S), _, _).
scope("pytest-no-broad-raises", M) :- module(M, _, _).
violation("pytest-no-broad-raises", O, S) :-
    target(S, "pytest.raises"), arg(S, 0, E), pytest_broad_exc(E),
    not arg(S, "match", _), not arg(S, 1, _), not pytest_checked_exc(S), call(S, O, _, _).

rule("pytest-no-sleep-in-tests", warn).
title("pytest-no-sleep-in-tests", "Tests do not call time.sleep directly").
why("pytest-no-sleep-in-tests", "Fixed sleeps slow down the test suite and flake on busy CI machines.").
fix("pytest-no-sleep-in-tests", "Use a fake clock, monkeypatch, or a polling helper with a short timeout.").
applies("pytest-no-sleep-in-tests", "*test*.py").

scope("pytest-no-sleep-in-tests", M) :- module(M, _, _).
violation("pytest-no-sleep-in-tests", T, S) :-
    test(T), call(S, T, _, _), target(S, "time.sleep").
