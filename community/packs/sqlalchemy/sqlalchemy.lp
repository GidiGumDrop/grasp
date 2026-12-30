% SQLAlchemy: bound parameters for text() and no debug SQL echo left enabled.

sqlalchemy_code(P) :- file(P, code, _).

rule("sqlalchemy-no-raw-text-from-values", error).
title("sqlalchemy-no-raw-text-from-values", "SQLAlchemy text() queries are not built from values").
why("sqlalchemy-no-raw-text-from-values", "Interpolating values into sqlalchemy.text() with f-strings, % or + bypasses parameter binding and allows SQL injection.").
fix("sqlalchemy-no-raw-text-from-values", "Use named bind parameters like text(\"SELECT ... WHERE id = :id\") and pass values via params or execute(stmt, {\"id\": val}).").
applies("sqlalchemy-no-raw-text-from-values", "*.py").

sqlalchemy_text(S) :- target(S, ("sqlalchemy.text";"sqlalchemy.sql.text";"sqlalchemy.sql.expression.text")).
scope("sqlalchemy-no-raw-text-from-values", M) :- module(M, _, _).
violation("sqlalchemy-no-raw-text-from-values", O, at(P,L,N)) :-
    sqlalchemy_text(at(P,L,N)), arg(at(P,L,N), 0, other),
    call(at(P,L,N), O, _, _), sqlalchemy_code(P).

rule("sqlalchemy-no-echo-enabled", warn).
title("sqlalchemy-no-echo-enabled", "SQLAlchemy engines do not hardcode echo=True").
why("sqlalchemy-no-echo-enabled", "Hardcoding echo=True logs every SQL statement and bound parameter to stdout, leaking PII or credentials and flooding production logs.").
fix("sqlalchemy-no-echo-enabled", "Remove echo=True or drive it from configuration (such as echo=settings.sql_echo).").
applies("sqlalchemy-no-echo-enabled", "*.py").

sqlalchemy_engine(S) :- target(S, ("sqlalchemy.create_engine";"sqlalchemy.ext.asyncio.create_async_engine")).
scope("sqlalchemy-no-echo-enabled", M) :- module(M, _, _).
violation("sqlalchemy-no-echo-enabled", O, at(P,L,N)) :-
    sqlalchemy_engine(at(P,L,N)), arg(at(P,L,N), "echo", int(1)),
    call(at(P,L,N), O, _, _), sqlalchemy_code(P).
