% FastAPI's dependency graph, derived from generic facts. Reusable across repos.

% depends(X,Y): resolving X makes FastAPI resolve Y.
di_marker("fastapi.Depends"). di_marker("fastapi.Security").
di_marker("fastapi.param_functions.Depends"). di_marker("fastapi.param_functions.Security").

% Depends(...) in a signature, or inside an alias such as X = Annotated[T, Depends(y)].
depends_call(S,X) :- call(S,X,(param;header),_), target(S,M), di_marker(M).
depends_arg(S,V)  :- depends_call(S,_), arg(S,0,V).
depends_arg(S,V)  :- depends_call(S,_), arg(S,"dependency",V).
depends(X,Y) :- depends_call(S,X), depends_arg(S,ref(Y)).
% Depends(factory(...)): whatever the factory is, or returns.
depends(X,Y) :- depends_call(S,X), depends_arg(S,result(C)), target(C,Y).
% Depends(Class(...)) calls the instance; X = factory(...) holds what the factory returned.
depends(X,M) :- depends_call(S,X), depends_arg(S,result(C)), target(C,K), member(M,K), named(M,"__call__").
depends(X,F) :- call(S,X,header,_), def(X,variable,_,_), target(S,F), def(F,function,_,_).
% A parameter annotated with an alias, and aliases built from aliases.
depends(X,Y) :- param_ref(X,_,Y), def(Y,variable,_,_).
depends(X,Y) :- def(X,variable,_,_), ref(X,Y,header), def(Y,variable,_,_).
% Callable instances and classes resolve through __call__ and __init__; factories through closures.
depends(X,M) :- var_type(X,C), member(M,C), named(M,"__call__").
depends(C,M) :- def(C,class,_,_), member(M,C), named(M,"__init__").
depends(X,F) :- member(F,X), def(F,function,_,_), def(X,(function;method),_,_).

% undecided(X): X has a dependency grasp could not see through.
undecided(X) :- depends_call(S,X), depends_arg(S,(unknown;other)).

% Routers, and which of them are reachable without passing a guard.
router_type("fastapi.APIRouter"). router_type("fastapi.FastAPI").
router(R) :- receiver(S,T), on(S,R), router_type(T).
router(R) :- on(S,R), call(S,_,decorator,V), verb(V).
includes(P,R,S) :- call(S,_,_,("include_router";"mount")), on(S,P), arg(S,0,ref(R)).
includes(P,R,S) :- call(S,_,_,"mount"), on(S,P), arg(S,1,ref(R)).
router(R) :- includes(_,R,_).
router(P) :- includes(P,_,_).

verb("get"). verb("post"). verb("put"). verb("patch"). verb("delete").
verb("api_route"). verb("head"). verb("options"). verb("websocket").
% route(F,R): function F handles a path on router R.
route(F,R) :- call(S,F,decorator,V), verb(V), on(S,R), arg(S,0,_).
route(F,R) :- call(S,_,_,("add_api_route";"add_route")), on(S,R), arg(S,1,ref(F)).

% dependencies=[Depends(x)] on a router, an include, or a route.
extra(R,Y)  :- call(S,R,header,_), router(R), arg(S,"dependencies",result(C)), depends_site_arg(C,Y).
extra(S,Y)  :- includes(_,_,S), arg(S,"dependencies",result(C)), depends_site_arg(C,Y).
extra(F,Y)  :- route(F,_), call(S,F,decorator,_), arg(S,"dependencies",result(C)), depends_site_arg(C,Y).
depends_site_arg(C,Y) :- target(C,M), di_marker(M), arg(C,0,ref(Y)).
depends_site_arg(C,Y) :- target(C,M), di_marker(M), arg(C,0,result(D)), target(D,Y).
