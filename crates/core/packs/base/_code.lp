% What the rules in this directory look at: the project's own code. Tests, examples, migrations
% and generated files are left out. To leave out more: exclude("path/*").

code_file(P) :- file(P, code, _).
aside(M) :- module(M, _, _), segment(M, ("tests";"test";"migrations";"alembic")).

own(F, at(P,L,N)) :- def(F, (function;method), M, at(P,L,N)), code_file(P), not aside(M).
own_call(at(P,L,N), O) :- call(at(P,L,N), O, _, _), code_file(P).

% The program itself, without the scripts and pages around it.
app(M, P) :- module(M, P, _), code_file(P), not aside(M), not around(M).
around(M) :- module(M, _, _), segment(M, ("scripts";"docs";"www";"examples";"benchmarks")).
