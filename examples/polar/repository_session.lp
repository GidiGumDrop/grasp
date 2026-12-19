rule("repository-session", error).
title("repository-session", "Repository methods use self.session, never a session parameter").
why("repository-session", "A repository is built with from_session(session). A second session argument lets callers mix transactions and hides which one a query runs on.").
fix("repository-session", "Drop the parameter and use self.session. Take domain arguments only.").
applies("repository-session", "polar/*repository*.py").

repository_class("polar.kit.repository.base.RepositoryBase").
repository_class("polar.kit.repository.base.RepositoryProtocol").
repository_class(C) :- base(C,B), repository_class(B).

factory("__init__"). factory("from_session").
repository_method(F) :- member(F,C), repository_class(C), def(F,method,_,_), named(F,N), not factory(N).
scope("repository-session", F) :- repository_method(F).
violation("repository-session", F, At) :- repository_method(F), param_type(F,_,T), session_class(T), def(F,_,_,At).
exemplar("repository-session", F) :- repository_method(F), call(S,F,body,_), is_session(S).
