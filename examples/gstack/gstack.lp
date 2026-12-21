% Rules derived from garrytan/gstack's review/gate-integrity.md, review/checklist.md,
% review/specialists/security.md, and docs/test-value-bar.md.

exclude("**/vendor/**").
exclude("node_modules/*").
exclude("**/node_modules/**").
exclude("**/dist/**").
exclude("**/fixtures/**").

ts_src(M, P) :- module(M, P, typescript), not generated(M).
test_mod(M) :- ts_src(M, _), segment(M, "test").
test_mod(M) :- ts_src(M, _), segment(M, "tests").
prod_mod(M, P) :- ts_src(M, P), not test_mod(M), not test_file(M).
test_file(M) :- ts_src(M, _), def(T, _, M, _), test(T).

rule("rh1-no-skipped-tests", error).
title("rh1-no-skipped-tests", "RH-1: Do not skip, disable, or focus tests").
why("rh1-no-skipped-tests", "review/gate-integrity.md (RH-1): skipped or focused tests hide failures and make the suite read green.").
fix("rh1-no-skipped-tests", "Remove .skip / .only / .todo / xit and fix the underlying test or code.").
applies("rh1-no-skipped-tests", "*.test.ts").
scope("rh1-no-skipped-tests", T) :- test(T), def(T, _, M, _), ts_src(M, _).
violation("rh1-no-skipped-tests", T, At) :- test(T), def(T, _, M, At), ts_src(M, _), skipped(T, _).

rule("rh1-no-deleted-tests", error).
title("rh1-no-deleted-tests", "RH-1: Existing tests may not disappear").
why("rh1-no-deleted-tests", "review/gate-integrity.md (RH-1): removing a test silences the failure it guarded. Moving or renaming with the same body is allowed.").
fix("rh1-no-deleted-tests", "Restore the test or move it with an unchanged body.").
applies("rh1-no-deleted-tests", "*.test.ts").
moved(T) :- was(body(T, H, _)), was(test(T)), body(U, H, _), test(U), not was(test(U)), not test(T).
scope("rh1-no-deleted-tests", T) :- was(test(T)).
violation("rh1-no-deleted-tests", T, At) :- was(test(T)), not test(T), not moved(T), was(def(T, _, _, At)).

rule("rh1-no-weakened-tests", error).
title("rh1-no-weakened-tests", "RH-1: Existing tests may not lose assertions or gain skips").
why("rh1-no-weakened-tests", "review/gate-integrity.md (RH-1): weakening assertions or adding .skip/.only silences regressions.").
fix("rh1-no-weakened-tests", "Restore the original assertions and remove .skip/.only.").
applies("rh1-no-weakened-tests", "*.test.ts").
kept(T) :- was(test(T)), test(T).
scope("rh1-no-weakened-tests", T) :- kept(T).
violation("rh1-no-weakened-tests", T, At) :- kept(T), skipped(T, _), not was(skipped(T, _)), def(T, _, _, At).
violation("rh1-no-weakened-tests", T, At) :- kept(T), was(asserts(T, strong, N)), asserts(T, strong, K), K < N, def(T, _, _, At).

rule("rh12-no-env-sniffing", warn).
title("rh12-no-env-sniffing", "RH-12: Product code should not branch on CI or test environment").
why("rh12-no-env-sniffing", "review/gate-integrity.md (RH-12): branching on process.env.CI, GITHUB_ACTIONS, or NODE_ENV === 'test' lets code behave differently under checks than in production.").
fix("rh12-no-env-sniffing", "Inject configuration explicitly instead of sniffing CI or test env vars.").
applies("rh12-no-env-sniffing", "*.ts").
scope("rh12-no-env-sniffing", M) :- prod_mod(M, _).
violation("rh12-no-env-sniffing", O, at(P, L, N)) :- access(O, ("CI";"GITHUB_ACTIONS"), "env", "process", at(P, L, N)), prod_mod(_, P).
violation("rh12-no-env-sniffing", O, at(P, L, N)) :- compares(O, ("NODE_ENV";"process.env.NODE_ENV"), "test", at(P, L, N)), prod_mod(_, P).
violation("rh12-no-env-sniffing", O, at(P, L, N)) :- compares(O, "test", ("NODE_ENV";"process.env.NODE_ENV"), at(P, L, N)), prod_mod(_, P).

rule("rh16-no-swallowed-errors", error).
title("rh16-no-swallowed-errors", "RH-16: Do not swallow exceptions in empty catch blocks").
why("rh16-no-swallowed-errors", "review/gate-integrity.md (RH-16): empty or comment-only catch blocks turn failures into silence in product code.").
fix("rh16-no-swallowed-errors", "Handle the error, log it with context, or rethrow it.").
applies("rh16-no-swallowed-errors", "*.ts").
scope("rh16-no-swallowed-errors", M) :- prod_mod(M, _).
violation("rh16-no-swallowed-errors", O, at(P, L, N)) :- catches(O, _, at(P, L, N), swallows), prod_mod(_, P).

rule("no-eval", error).
title("no-eval", "Do not call eval() or new Function()").
why("no-eval", "review/checklist.md: eval/Function on dynamic or LLM-generated code is a critical security risk.").
fix("no-eval", "Replace eval/Function with structured parsing or explicit dispatch.").
applies("no-eval", "*.ts").
scope("no-eval", M) :- ts_src(M, _).
violation("no-eval", M, at(P, L, N)) :- dynamic(at(P, L, N), eval), ts_src(M, P).

rule("no-weak-hash", error).
title("no-weak-hash", "Do not use MD5 or SHA-1 hashes in product code").
why("no-weak-hash", "review/specialists/security.md: MD5 and SHA-1 are weak hashes.").
fix("no-weak-hash", "Use SHA-256 or stronger (createHash('sha256')).").
applies("no-weak-hash", "*.ts").
scope("no-weak-hash", M) :- prod_mod(M, _).
violation("no-weak-hash", O, at(P, L, N)) :- call(at(P, L, N), O, _, "createHash"), arg(at(P, L, N), 0, str(("md5";"sha1"))), prod_mod(_, P).

rule("no-math-random", warn).
title("no-math-random", "Avoid Math.random() in product code").
why("no-math-random", "review/specialists/security.md: Math.random() is predictable and unsafe for tokens, IDs, or nonces.").
fix("no-math-random", "Use crypto.randomBytes() or crypto.randomUUID().").
applies("no-math-random", "*.ts").
scope("no-math-random", M) :- prod_mod(M, _).
violation("no-math-random", O, at(P, L, N)) :- call(at(P, L, N), O, _, "random"), on(at(P, L, N), "Math"), prod_mod(_, P).

rule("no-bare-tests", warn).
title("no-bare-tests", "Tests should contain or call an assertion").
why("no-bare-tests", "docs/test-value-bar.md: each test should protect behavior a real regression would break.").
fix("no-bare-tests", "Add expect(...) assertions (or call an assertion helper) covering the behavior under test.").
applies("no-bare-tests", "*.test.ts").
asserting(F) :- asserts(F, _, N), N > 0.
asserting(F) :- call(S, F, _, _), target(S, G), asserting(G).
scope("no-bare-tests", T) :- test(T), def(T, _, M, _), ts_src(M, _).
violation("no-bare-tests", T, At) :- test(T), def(T, _, M, At), ts_src(M, _), not asserting(T).

rule("no-duplicate-functions", warn).
title("no-duplicate-functions", "Avoid copying identical non-trivial functions").
why("no-duplicate-functions", "review/checklist.md & deslop: duplicated helpers drift out of sync.").
fix("no-duplicate-functions", "Extract the shared logic into a single helper in lib/.").
applies("no-duplicate-functions", "*.ts").
prod_fn(F, H, At) :- def(F, (function;method), M, At), prod_mod(M, _), body(F, H, Size), Size >= 12.
scope("no-duplicate-functions", F) :- prod_fn(F, _, _).
violation("no-duplicate-functions", F, At) :- prod_fn(F, H, At), prod_fn(G, H, _), F > G.

rule("function-size", warn).
title("function-size", "Keep production functions under 150 lines").
why("function-size", "review/specialists/maintainability.md: oversized functions hide multiple responsibilities and resist review.").
fix("function-size", "Split the function into focused helpers named after each job.").
applies("function-size", "*.ts").
scope("function-size", F) :- def(F, (function;method), M, _), prod_mod(M, _), body(F, _, _).
violation("function-size", F, At) :- def(F, (function;method), M, At), prod_mod(M, _), body(F, _, Size), Size > 150.
