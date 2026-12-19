rule("no-session-commit", error).
title("no-session-commit", "Never call session.commit()").
why("no-session-commit", "The request or task middleware commits once at the end. An early commit makes half-finished work permanent if a later step fails.").
fix("no-session-commit", "Remove the commit. Use `await session.flush()` if you need generated values or constraints checked before the request ends.").
applies("no-session-commit", "polar/*.py").

session_class("polar.kit.db.postgres.AsyncSession").
session_class("polar.kit.db.postgres.AsyncReadSession").
session_class("sqlalchemy.ext.asyncio.AsyncSession").
session_class("sqlalchemy.ext.asyncio.session.AsyncSession").
session_class("sqlalchemy.orm.Session").
session_class("sqlalchemy.orm.session.Session").
session_class(C) :- base(C,B), session_class(B).
is_session(S) :- receiver(S,T), session_class(T).

% The modules that own the transaction boundary.
owns_transaction("polar.middlewares").
owns_transaction("polar.worker").
owns_transaction(M) :- within(M,P), owns_transaction(P), module(M,_,_).

app_commit(S,F) :- call(S,F,body,"commit"), def(F,_,M,_), within(M,"polar"), not owns_transaction(M).
scope("no-session-commit", F) :- call(S,F,body,_), is_session(S), def(F,_,M,_), within(M,"polar").
violation("no-session-commit", F, S) :- app_commit(S,F), is_session(S).
% Reaching the method by name is the same call in disguise.
violation("no-session-commit", F, S) :- call(S,F,body,"getattr"), arg(S,1,str("commit")), def(F,_,M,_), within(M,"polar"), not owns_transaction(M).
typed(S) :- receiver(S,_).
unknown("no-session-commit", F, S) :- app_commit(S,F), not typed(S).
exemplar("no-session-commit", F) :- call(S,F,body,"flush"), is_session(S), def(F,_,M,_), within(M,"polar"), segment(M,"service").
