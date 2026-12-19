% Where things live: polar/{module}/{auth,endpoints,service,repository,schemas,tasks}.py

rule("tasks-in-tasks-module", error).
title("tasks-in-tasks-module", "Background jobs live in a tasks module").
why("tasks-in-tasks-module", "Workers import tasks modules to register actors. One defined elsewhere is easy to miss and may never run.").
fix("tasks-in-tasks-module", "Move the actor to the module's tasks.py and keep the logic in service.py.").
applies("tasks-in-tasks-module", "polar/*.py").

actor(F) :- decorated(F,"polar.worker.actor").
scope("tasks-in-tasks-module", F) :- actor(F), app_def(F,_,_,_).
violation("tasks-in-tasks-module", F, At) :- actor(F), app_def(F,_,M,At), not segment(M,"tasks").
exemplar("tasks-in-tasks-module", F) :- actor(F), def(F,_,M,_), segment(M,"tasks").

rule("authenticators-in-auth-module", error).
title("authenticators-in-auth-module", "Authenticators are defined in an auth module").
why("authenticators-in-auth-module", "Who may call a module should be readable in one place.").
fix("authenticators-in-auth-module", "Define it in the module's auth.py as an Annotated alias and import `auth`.").
applies("authenticators-in-auth-module", "polar/*.py").

auth_home(M) :- segment(M,("auth";"authz")), app(M).
makes_authenticator(S,O) :- call(S,O,_,_), target(S,"polar.auth.dependencies.Authenticator").
scope("authenticators-in-auth-module", O) :- makes_authenticator(_,O), app_def(O,_,_,_).
violation("authenticators-in-auth-module", O, S) :- makes_authenticator(S,O), app_def(O,_,M,_), not auth_home(M).

rule("repositories-in-repository-module", error).
title("repositories-in-repository-module", "Repositories are defined in a repository module").
why("repositories-in-repository-module", "Callers and reviewers look for queries there.").
fix("repositories-in-repository-module", "Move the class to the module's repository.py.").
applies("repositories-in-repository-module", "polar/*.py").

scope("repositories-in-repository-module", C) :- repository_class(C), app_def(C,class,_,_).
violation("repositories-in-repository-module", C, At) :- repository_class(C), app_def(C,class,M,At), not segment(M,"repository").

rule("models-in-models-package", error).
title("models-in-models-package", "SQLAlchemy models live in polar.models").
why("models-in-models-package", "Models are global, not per module; Alembic and relationships need to find them all.").
fix("models-in-models-package", "Move the class under polar/models and export it from polar.models.").
applies("models-in-models-package", "polar/*.py").

model_home(M) :- within(M,"polar.models").
model_home(M) :- within(M,"polar.kit").
% Only classes that own a table: typed views of a model may live next to their user.
table(C) :- model(C), member(T,C), named(T,"__tablename__").
scope("models-in-models-package", C) :- table(C).
violation("models-in-models-package", C, At) :- table(C), app_def(C,class,M,At), not model_home(M).

rule("imports-at-top", error).
title("imports-at-top", "Imports sit at module top, never inside functions").
why("imports-at-top", "A nested import hides a dependency, usually a cycle that should be broken instead.").
fix("imports-at-top", "Move the import to the top. If that creates a cycle, move the shared code to a module both can import.").
applies("imports-at-top", "polar/*.py").

scope("imports-at-top", M) :- imports(M,_,_,top), app(M).
violation("imports-at-top", M, At) :- imports(M,_,At,nested), app(M).

rule("service-alias", error).
title("service-alias", "Import service singletons under a *_service name").
why("service-alias", "`customer.get(...)` reads like a model; `customer_service.get(...)` does not, and cannot shadow a local `customer`.").
fix("service-alias", "from polar.customer.service import customer as customer_service").
applies("service-alias", "polar/*.py").

singleton(V) :- var_type(V,C), def(V,variable,M,_), segment(M,"service"), def(C,class,_,_), last_word(N,"service"), named(C,N).
service_import(M,L,V,At) :- alias(M,L,V,At), singleton(V), app(M).
scope("service-alias", V) :- service_import(_,_,V,_).
violation("service-alias", M, At) :- service_import(M,L,_,At), not last_word(L,"service").

rule("backoffice-router", error).
title("backoffice-router", "Backoffice modules use BackofficeRouter").
why("backoffice-router", "APIRouter adds public API behavior (versioning, OpenAPI tags) that HTML views must not have.").
fix("backoffice-router", "from polar.backoffice.routing import BackofficeRouter").
applies("backoffice-router", "polar/backoffice/*.py").

scope("backoffice-router", V) :- call(S,V,header,_), target(S,"polar.backoffice.routing.BackofficeRouter").
violation("backoffice-router", V, S) :- call(S,V,header,_), target(S,"polar.routing.APIRouter"), def(V,_,M,_), within(M,"polar.backoffice").
