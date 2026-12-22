% requests: https://requests.readthedocs.io/en/latest/user/advanced/#timeouts

rule("requests-has-timeout", error).
title("requests-has-timeout", "A call made with requests says how long it may take").
why("requests-has-timeout", "requests waits forever unless it is told not to. One server that stops answering then holds every worker that calls it.").
fix("requests-has-timeout", "Pass timeout=, for example timeout=(3, 30): seconds to connect, and to wait for data.").
applies("requests-has-timeout", "*.py").

requests_verb(("get";"post";"put";"patch";"delete";"head";"options";"request")).
requests_call(S) :- target(S, ("requests.get";"requests.post";"requests.put";"requests.patch")).
requests_call(S) :- target(S, ("requests.delete";"requests.head";"requests.options";"requests.request")).
requests_call(S) :- receiver(S, ("requests.Session";"requests.sessions.Session")), call(S, _, _, V), requests_verb(V).
% `**options` may have it.
requests_limited(S) :- arg(S, ("timeout";"**"), _).
scope("requests-has-timeout", M) :- module(M, _, _).
violation("requests-has-timeout", O, at(P,L,N)) :-
    requests_call(at(P,L,N)), not requests_limited(at(P,L,N)),
    call(at(P,L,N), O, _, _), file(P, code, _).
