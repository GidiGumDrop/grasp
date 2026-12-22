% FastAPI routes and who may call them.

rule("no-dropped-auth", error).
title("no-dropped-auth", "A route does not lose its authentication").
why("no-dropped-auth", "The route keeps working and every test still passes, so an endpoint opened by accident goes unnoticed.").
fix("no-dropped-auth", "Put the dependency back. If the route is meant to be public now, accept it in the baseline.").
applies("no-dropped-auth", "*.py").

auth_word(("auth";"oauth";"authenticated";"authenticate";"authenticator";"authorize";"authorized";"login";"principal")).
auth_word(("permission";"permissions";"scope";"scopes";"current";"superuser";"admin";"credentials")).
says_auth(N) :- word(N, W), auth_word(W).
% Said by a parameter, by a dependency of one, of the decorator, or of the router it is on.
guard(F, N) :- route(F, _, _), param(F, _, N), says_auth(N).
guard(F, N) :- route(F, _, _), ref(F, D, (param;decorator)), named(D, N), says_auth(N).
guard(F, N) :- route(F, _, _), def(F, _, M, _), router(V, M), ref(V, D, header), named(D, N), says_auth(N).
router(V, M) :- def(V, variable, M, _), ref(V, ("fastapi.APIRouter";"fastapi.FastAPI"), header).
% Or by what the router is included in, however far up, or with.
guard(F, N) :- route(F, _, _), call(S, F, decorator, _), on(S, V), router_guard(V, N).
includes(W, V, S) :- call(S, _, _, "include_router"), arg(S, 0, ref(V)), on(S, W).
router_guard(V, N) :- includes(W, V, _), ref(W, D, header), named(D, N), says_auth(N).
router_guard(V, N) :- includes(W, V, _), router_guard(W, N).
router_guard(V, N) :-
    includes(_, V, S), arg(S, "dependencies", result(R)), arg(R, 0, ref(D)), named(D, N), says_auth(N).
had_guard(F, N) :- was(route(F, _, _)), was(param(F, _, N)), says_auth(N).
had_guard(F, N) :- was(route(F, _, _)), was(ref(F, D, (param;decorator))), was(named(D, N)), says_auth(N).
still_guarded(F) :- guard(F, _).
scope("no-dropped-auth", F) :- was(route(F, _, _)).
violation("no-dropped-auth", (F, N), At) :- had_guard(F, N), route(F, _, _), not still_guarded(F), def(F, _, _, At).

rule("route-has-auth", warn).
title("route-has-auth", "A route says who may call it").
why("route-has-auth", "Nothing fails when a new route is left open to everyone.").
fix("route-has-auth", "Add the dependency the other routes use. Accept routes that are meant to be public in the baseline.").
applies("route-has-auth", "*.py").

scope("route-has-auth", F) :- route(F, _, _).
violation("route-has-auth", F, At) :- route(F, _, _), not still_guarded(F), own(F, At).
