rule("endpoint-auth", error).
title("endpoint-auth", "Every HTTP endpoint authenticates its caller or is listed as public").
why("endpoint-auth", "An endpoint without an auth_subject dependency is public. Forgetting it exposes data silently: nothing fails, no test breaks.").
fix("endpoint-auth", "Take `auth_subject: auth.<Resource>Read` or `...Write` from the module's auth.py (an Annotated alias around Authenticator). Dashboard-only routes use WebUserSession from polar.auth.dependencies. A deliberately public endpoint must be added to the public list by a human.").
applies("endpoint-auth", "polar/*endpoints*.py").
applies("endpoint-auth", "polar/*auth.py").
on_unknown("endpoint-auth", block).

% What counts as authenticating.
authenticates(X) :- call(S,X,_,_), target(S,"polar.auth.dependencies.Authenticator").
authenticates("polar.backoffice.dependencies.get_admin") :- def("polar.backoffice.dependencies.get_admin",_,_,_).
authenticates(X) :- depends(X,Y), authenticates(Y).

guarded(X) :- extra(X,Y), authenticates(Y).
% A router is open if some chain of includes reaches it without passing a guard.
included(R) :- includes(_,R,_).
open(R) :- router(R), not included(R), not guarded(R).
open(R) :- includes(P,R,S), open(P), not guarded(S), not guarded(R).

endpoint(F) :- route(F,_), def(F,_,M,_), within(M,"polar").
safe(F) :- endpoint(F), authenticates(F).
safe(F) :- endpoint(F), guarded(F).
exposed(F) :- endpoint(F), route(F,R), open(R), not safe(F).

scope("endpoint-auth", F) :- endpoint(F).
violation("endpoint-auth", F, At) :- exposed(F), not public(F), not murky(F), def(F,_,_,At).
unknown("endpoint-auth", F, At) :- exposed(F), not public(F), murky(F), def(F,_,_,At).
% murky: an unresolved dependency could have been the authenticator.
hidden(X) :- undecided(X).
hidden(X) :- depends(X,Y), hidden(Y).
murky(F) :- endpoint(F), hidden(F).
exemplar("endpoint-auth", F) :- endpoint(F), authenticates(F), call(S,F,decorator,"get").

% A handler registered through a variable: grasp cannot tell which function it is.
registers(S) :- call(S,_,_,("add_api_route";"add_route")), on(S,R), router(R).
registers_known(S) :- registers(S), arg(S,1,ref(F)), def(F,(function;method),_,_).
unknown("endpoint-auth", O, S) :- registers(S), not registers_known(S), call(S,O,_,_), def(O,_,M,_), within(M,"polar").
