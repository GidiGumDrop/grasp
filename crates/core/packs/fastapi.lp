% Starter pack: fastapi
% Common FastAPI rules: routes declare an auth/Depends dependency, helpers avoid session.commit().

rule("route-has-auth", warn).
title("route-has-auth", "API routes declare an explicit dependency (e.g. Depends)").
why("route-has-auth", "Missing auth dependencies expose endpoints accidentally when new routes are added.").
fix("route-has-auth", "Add an auth dependency parameter via Depends(...) or mark the route intentionally public.").
applies("route-has-auth", "*.py").

has_dep(F) :- param_ref(F, _, D), named(D, "Depends").
has_dep(F) :- param_ref(F, _, "Depends").
has_dep(F) :- call(_, F, _, "Depends").
scope("route-has-auth", F) :- route(F, _, _).
violation("route-has-auth", F, At) :- route(F, _, _), not has_dep(F), def(F, _, _, At).

rule("no-session-commit", warn).
title("no-session-commit", "Do not call session.commit() inside helper functions").
why("no-session-commit", "Committing inside helpers breaks request-level transaction boundaries and rollback safety.").
fix("no-session-commit", "Use session.flush() and let the request/unit-of-work boundary commit.").
applies("no-session-commit", "*.py").

session_class("sqlalchemy.orm.Session").
session_class("sqlalchemy.orm.session.Session").
session_class("sqlalchemy.ext.asyncio.AsyncSession").
session_class("sqlalchemy.ext.asyncio.session.AsyncSession").
session_class(C) :- base(C, B), session_class(B).

scope("no-session-commit", F) :- def(F, (function;method), M, _), module(M, _, python).
violation("no-session-commit", O, At) :-
    call(At, O, _, "commit"),
    receiver(At, T),
    session_class(T).
