% Files and functions small enough to read. The limits are a matter of taste: change them here.

max_file_lines(800).
max_function_size(100).

rule("file-size", warn).
title("file-size", "Files stay short enough to know").
why("file-size", "A file that grows with every feature ends up holding several, and nobody can keep it in mind.").
fix("file-size", "Split it along a seam: one file for each job.").
applies("file-size", "*").

scope("file-size", P) :- code_file(P).
violation("file-size", P, at(P, 1, 0)) :- file(P, code, N), max_file_lines(Max), N > Max.

rule("function-size", warn).
title("function-size", "Functions stay short enough to read in one go").
why("function-size", "A long function does several jobs, and a change to one breaks another three screens away.").
fix("function-size", "Split it into functions named after the jobs it does.").
applies("function-size", "*").

% Size counts statements and calls.
scope("function-size", F) :- own(F, _).
violation("function-size", F, At) :- own(F, At), body(F, _, N), max_function_size(Max), N > Max.
