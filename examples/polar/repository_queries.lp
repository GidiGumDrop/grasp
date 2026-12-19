rule("queries-in-repository", error).
title("queries-in-repository", "All database queries live in repository files").
why("queries-in-repository", "Repositories apply soft-delete filtering and organization scoping. A query built elsewhere has to remember both.").
fix("queries-in-repository", "Add a method to the module's repository.py built on self.get_base_statement(), and call it through <Name>Repository.from_session(session).").
applies("queries-in-repository", "polar/*.py").

select_fn("sqlalchemy.select"). select_fn("sqlalchemy.sql.select"). select_fn("sqlalchemy.future.select").
select_fn("sqlalchemy.sql.expression.select").

allowed_module(M) :- segment(M,"repository").
% Definitions of the query layer itself, and column expressions on models.
allowed_module(M) :- within(M,"polar.kit").
allowed_module(M) :- within(M,"polar.models").

statement_fn(T) :- select_fn(T).
statement_fn("sqlalchemy.text"). statement_fn("sqlalchemy.update"). statement_fn("sqlalchemy.delete"). statement_fn("sqlalchemy.insert").
statement_fn("sqlalchemy.dialects.postgresql.insert").

query(S,F,M) :- target(S,T), statement_fn(T), call(S,F,_,_), def(F,_,M,_), within(M,"polar").
scope("queries-in-repository", F) :- query(_,F,_).
violation("queries-in-repository", F, S) :- query(S,F,M), not allowed_module(M).
exemplar("queries-in-repository", F) :- call(S,F,body,"get_base_statement"), def(F,method,M,_), segment(M,"repository").
