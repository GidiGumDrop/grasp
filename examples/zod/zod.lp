% Rules derived from colinhacks/zod's AGENTS.md.

exclude("packages/bench/*").
exclude("packages/zod/src/v3/benchmarks/*").
exclude("packages/zod/src/v4/benchmarks/*").
exclude("packages/treeshake/*").
exclude("packages/docs/*").
exclude("play.ts").

ts_src(M, P) :- module(M, P, typescript), not generated(M).

rule("no-console-log", error).
title("no-console-log", "No console.log statements in tests or production code").
why("no-console-log", "AGENTS.md (Rules): no log statements (console.log, debugger) in tests or production code.").
fix("no-console-log", "Remove console.log() before committing; use play.ts for quick experimentation.").
applies("no-console-log", "packages/zod/src/*.ts").
scope("no-console-log", M) :- ts_src(M, _).
violation("no-console-log", F, At) :- call(At, F, _, "log"), on(At, "console"), def(F, _, M, _), ts_src(M, _).
violation("no-console-log", M, At) :- call(At, M, _, "log"), on(At, "console"), ts_src(M, _).

rule("no-branch-on-schema-type", error).
title("no-branch-on-schema-type", "Do not branch on specific schema types in shared code").
why("no-branch-on-schema-type", "AGENTS.md (Rules): express shared behavior as structural properties instead of def.type === \"optional\" checks.").
fix("no-branch-on-schema-type", "Replace def.type === \"...\" conditionals with a structural property on the schema internals.").
applies("no-branch-on-schema-type", "packages/zod/src/*.ts").
schema_wrapper("optional"). schema_wrapper("nonoptional"). schema_wrapper("nullable").
schema_wrapper("readonly"). schema_wrapper("default"). schema_wrapper("prefault").
schema_wrapper("catch"). schema_wrapper("promise"). schema_wrapper("transform").
schema_wrapper("pipe"). schema_wrapper("array"). schema_wrapper("set"). schema_wrapper("lazy").
scope("no-branch-on-schema-type", M) :- ts_src(M, _).
violation("no-branch-on-schema-type", F, At) :- compares(F, "def.type", W, At), schema_wrapper(W), def(F, _, M, _), ts_src(M, _).

rule("no-skipped-tests", error).
title("no-skipped-tests", "Do not skip tests").
why("no-skipped-tests", "AGENTS.md (Rules): don't skip tests due to type issues - fix the types instead.").
fix("no-skipped-tests", "Remove .skip / xit and fix the underlying type or behavior.").
applies("no-skipped-tests", "*.test.ts").
scope("no-skipped-tests", T) :- test(T), def(T, _, M, _), ts_src(M, _).
violation("no-skipped-tests", T, At) :- test(T), def(T, _, M, At), ts_src(M, _), skipped(T, _).

rule("tests-assert", error).
title("tests-assert", "Every test asserts behavior").
why("tests-assert", "AGENTS.md (Rules): test both success and failure cases with edge cases.").
fix("tests-assert", "Add expect(...) or type assertions covering both valid and invalid inputs.").
applies("tests-assert", "*.test.ts").
asserting(F) :- asserts(F, _, N), N > 0.
asserting(F) :- call(_, F, _, ("expectTypeOf";"assertEqual";"assertIs";"assertNever")).
scope("tests-assert", T) :- test(T), def(T, _, M, _), ts_src(M, _).
violation("tests-assert", T, At) :- test(T), def(T, _, M, At), ts_src(M, _), not asserting(T).
