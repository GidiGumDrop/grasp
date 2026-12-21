% Starter pack: security
% Blocks dynamic code evaluation, weak MD5/SHA1 hashes, and silently swallowed errors.

rule("no-eval", error).
title("no-eval", "Do not evaluate dynamic code strings").
why("no-eval", "eval() and new Function() execute arbitrary code and bypass static review.").
fix("no-eval", "Replace dynamic evaluation with structured parsing or explicit dispatch.").
applies("no-eval", "*").

scope("no-eval", M) :- module(M, _, _).
violation("no-eval", O, At) :- dynamic(At, eval), call(At, O, _, _).

rule("no-weak-hash", warn).
title("no-weak-hash", "Avoid MD5 and SHA-1 hashes").
why("no-weak-hash", "MD5 and SHA-1 are collision-prone and unsafe for integrity or security checks.").
fix("no-weak-hash", "Use SHA-256 (or stronger), or allowlist non-security checksums explicitly.").
applies("no-weak-hash", "*").

weak_hash("md5").
weak_hash("sha1").
scope("no-weak-hash", F) :- def(F, (function;method), _, _).
violation("no-weak-hash", O, At) :- call(At, O, _, N), weak_hash(N).
violation("no-weak-hash", O, At) :- call(At, O, _, "createHash"), arg(At, 0, str(("md5";"sha1"))).

rule("no-swallowed-errors", warn).
title("no-swallowed-errors", "Do not swallow exceptions or errors silently").
why("no-swallowed-errors", "Empty catch/except/if-err blocks hide failures and make bugs hard to diagnose.").
fix("no-swallowed-errors", "Handle the error explicitly, log it with context, or re-raise/return it.").
applies("no-swallowed-errors", "*").

scope("no-swallowed-errors", F) :- def(F, (function;method), _, _).
violation("no-swallowed-errors", O, At) :- catches(O, _, At, swallows).
