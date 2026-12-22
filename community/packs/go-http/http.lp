% Go's net/http: https://pkg.go.dev/net/http#Client and #Server. Neither has timeouts of its own.

go_http_call(at(P,L,N), O, T) :- target(at(P,L,N), T), call(at(P,L,N), O, _, _), file(P, code, _).

rule("go-http-no-default-client", warn).
title("go-http-no-default-client", "Requests are not made with the default HTTP client").
why("go-http-no-default-client", "http.Get and the like use http.DefaultClient, which never gives up on a server that stops answering. The goroutine and its connection are held for good.").
fix("go-http-no-default-client", "Use an http.Client with a Timeout, or http.NewRequestWithContext with a deadline.").
applies("go-http-no-default-client", "*.go").

scope("go-http-no-default-client", M) :- module(M, _, _).
violation("go-http-no-default-client", O, S) :-
    go_http_call(S, O, ("net/http.Get";"net/http.Head";"net/http.Post";"net/http.PostForm")).

rule("go-http-no-bare-server", warn).
title("go-http-no-bare-server", "A server is started with timeouts").
why("go-http-no-bare-server", "http.ListenAndServe has no way to set them. Clients that send their request a byte at a time then use up all connections.").
fix("go-http-no-bare-server", "Make an http.Server with ReadHeaderTimeout set, and call its ListenAndServe.").
applies("go-http-no-bare-server", "*.go").

scope("go-http-no-bare-server", M) :- module(M, _, _).
violation("go-http-no-bare-server", O, S) :-
    go_http_call(S, O, ("net/http.ListenAndServe";"net/http.ListenAndServeTLS";"net/http.Serve";"net/http.ServeTLS")).
