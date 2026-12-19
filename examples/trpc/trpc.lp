% Rules derived from trpc/trpc's AGENTS.md and .agents/skills/trpc-conventions/SKILL.md.

exclude("examples/*").
exclude("www/*").
exclude("scripts/*").
exclude("tooling/*").

ts_pkg(M) :- module(M, _, typescript), not generated(M).

rule("no-test-hooks", error).
title("no-test-hooks", "Do not use beforeEach, beforeAll, afterEach, or afterAll").
why("no-test-hooks", "trpc-conventions: each test sets up what it needs with using/await using disposables instead of Vitest hooks.").
fix("no-test-hooks", "Replace beforeEach/afterEach/beforeAll/afterAll with using/await using resource helpers.").
applies("no-test-hooks", "packages/*.ts").
hook_name("beforeEach"). hook_name("beforeAll"). hook_name("afterEach"). hook_name("afterAll").
scope("no-test-hooks", M) :- ts_pkg(M).
violation("no-test-hooks", F, At) :- call(At, F, _, N), hook_name(N), def(F, _, M, _), ts_pkg(M).
violation("no-test-hooks", M, At) :- call(At, M, _, N), hook_name(N), ts_pkg(M).

rule("no-internal-optional-params", error).
title("no-internal-optional-params", "Internal functions must not have optional or defaulted parameters").
why("no-internal-optional-params", "AGENTS.md / trpc-conventions: internal (non-exported) parameters are required; optionals belong only on public APIs.").
fix("no-internal-optional-params", "Remove the default/optional marker and pass absence explicitly as null or undefined from callers.").
applies("no-internal-optional-params", "packages/*.ts").
scope("no-internal-optional-params", F) :- def(F, function, M, _), ts_pkg(M), visibility(F, private), not test(F).
violation("no-internal-optional-params", F, At) :- def(F, function, M, At), ts_pkg(M), visibility(F, private), not test(F), optional(F, _).

rule("no-return-type-on-internal", warn).
title("no-return-type-on-internal", "Declare return types only on public APIs").
why("no-return-type-on-internal", "trpc-conventions: declare return types only on exported public APIs.").
fix("no-return-type-on-internal", "Remove the explicit return type annotation from internal helpers if TypeScript infers it cleanly.").
applies("no-return-type-on-internal", "packages/*.ts").
scope("no-return-type-on-internal", F) :- def(F, function, M, _), ts_pkg(M), visibility(F, private), not test(F).
violation("no-return-type-on-internal", F, At) :- def(F, function, M, At), ts_pkg(M), visibility(F, private), not test(F), returns(F, _).

rule("no-skipped-tests", error).
title("no-skipped-tests", "Do not skip tests").
why("no-skipped-tests", "trpc-conventions: add tests; do not weaken or skip existing ones.").
fix("no-skipped-tests", "Remove .skip / xit and fix the underlying behavior or test setup.").
applies("no-skipped-tests", "packages/*.ts").
scope("no-skipped-tests", T) :- test(T), def(T, _, M, _), ts_pkg(M).
violation("no-skipped-tests", T, At) :- test(T), def(T, _, M, At), ts_pkg(M), skipped(T, _).

rule("tests-assert", error).
title("tests-assert", "Every test asserts behavior").
why("tests-assert", "AGENTS.md / trpc-conventions: every bug fix has a regression test that fails without the fix.").
fix("tests-assert", "Add expect(...) assertions that fail without the fix.").
applies("tests-assert", "packages/*.ts").
asserting(F) :- asserts(F, _, N), N > 0.
scope("tests-assert", T) :- test(T), def(T, _, M, _), ts_pkg(M).
violation("tests-assert", T, At) :- test(T), def(T, _, M, At), ts_pkg(M), not asserting(T).
