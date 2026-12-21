% Starter pack: hygiene
% Keeps files and functions readable and stops copy-pasted function bodies.

rule("file-size", warn).
title("file-size", "Source files stay under 500 lines").
why("file-size", "Large files mix unrelated jobs and are hard to review or change safely.").
fix("file-size", "Split the file along a clean seam: one module per job or stage.").
applies("file-size", "*").

scope("file-size", M) :- lines(M, _).
violation("file-size", M, at(P, 1, 0)) :- lines(M, N), N > 500, module(M, P, _).

rule("function-size", warn).
title("function-size", "Functions stay small enough to read in one go").
why("function-size", "Long functions hide multiple responsibilities and invite regressions.").
fix("function-size", "Extract coherent steps into well-named helper functions.").
applies("function-size", "*").

scope("function-size", F) :- body(F, _, _).
violation("function-size", F, At) :- body(F, _, N), N > 100, def(F, _, _, At).

rule("no-duplicate-functions", warn).
title("no-duplicate-functions", "Avoid duplicate function bodies").
why("no-duplicate-functions", "Copy-pasted logic drifts when a bug fix only updates one copy.").
fix("no-duplicate-functions", "Reuse the existing function or extract a shared helper.").
applies("no-duplicate-functions", "*").

sizable(F, H) :- body(F, H, N), N >= 6, def(F, _, _, _).
scope("no-duplicate-functions", F) :- sizable(F, _).
violation("no-duplicate-functions", F, At) :- sizable(F, H), sizable(G, H), F > G, def(F, _, _, At).
