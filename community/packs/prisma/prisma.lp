% Prisma: safe raw queries and singleton client reuse.

prisma_code(P) :- file(P, code, _).

rule("prisma-no-unsafe-raw-from-values", error).
title("prisma-no-unsafe-raw-from-values", "Prisma raw SQL queries are not built from values").
why("prisma-no-unsafe-raw-from-values", "$queryRawUnsafe and $executeRawUnsafe run the string directly as SQL. Interpolating values into it opens SQL injection.").
fix("prisma-no-unsafe-raw-from-values", "Use tagged $queryRaw`...` / $executeRaw`...`, or pass a constant SQL template with $1 placeholders and parameter arguments.").
applies("prisma-no-unsafe-raw-from-values", "*.ts").
applies("prisma-no-unsafe-raw-from-values", "*.tsx").
applies("prisma-no-unsafe-raw-from-values", "*.js").
applies("prisma-no-unsafe-raw-from-values", "*.jsx").

prisma_raw_unsafe(S) :- call(S, _, _, ("$queryRawUnsafe";"$executeRawUnsafe")).
scope("prisma-no-unsafe-raw-from-values", M) :- module(M, _, _).
violation("prisma-no-unsafe-raw-from-values", O, at(P,L,N)) :-
    prisma_raw_unsafe(at(P,L,N)), arg(at(P,L,N), 0, other),
    call(at(P,L,N), O, _, _), prisma_code(P).

rule("prisma-no-client-in-function", warn).
title("prisma-no-client-in-function", "PrismaClient is instantiated once at module scope, not inside functions").
why("prisma-no-client-in-function", "Creating a new PrismaClient per request or function call opens a fresh connection pool each time and exhausts database connections.").
fix("prisma-no-client-in-function", "Create one PrismaClient instance in a shared module (such as lib/prisma.ts) and import it.").
applies("prisma-no-client-in-function", "*.ts").
applies("prisma-no-client-in-function", "*.tsx").
applies("prisma-no-client-in-function", "*.js").
applies("prisma-no-client-in-function", "*.jsx").

scope("prisma-no-client-in-function", M) :- module(M, _, _).
violation("prisma-no-client-in-function", O, at(P,L,N)) :-
    target(at(P,L,N), "@prisma/client.PrismaClient"),
    call(at(P,L,N), O, _, _), def(O, (function;method), _, _), prisma_code(P).
