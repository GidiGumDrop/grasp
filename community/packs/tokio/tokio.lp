% Tokio: avoid panicking nested block_on in async code and unbounded mpsc queues.

tokio_code(P) :- file(P, code, _).
tokio_module(M) :- module(M, _, rust), imports_package(M, "tokio", _).

rule("tokio-no-block-on-in-async", error).
title("tokio-no-block-on-in-async", "Async functions do not call block_on, directly or through a helper").
why("tokio-no-block-on-in-async", "Calling Tokio's Runtime::block_on or Handle::block_on inside an async runtime panics at runtime with 'Cannot start a runtime from within a runtime'.").
fix("tokio-no-block-on-in-async", "Await the future directly, or run blocking work inside tokio::task::spawn_blocking.").
applies("tokio-no-block-on-in-async", "*.rs").

tokio_block_call(at(P,L,N), F) :-
    call(at(P,L,N), F, _, "block_on"), def(F, _, M, _), tokio_module(M), tokio_code(P).
tokio_blocks(F) :- tokio_block_call(_, F).
tokio_blocks(F) :- call(S, F, _, _), target(S, G), tokio_blocks(G), not async(G).
scope("tokio-no-block-on-in-async", M) :- module(M, _, _).
violation("tokio-no-block-on-in-async", F, S) :- async(F), tokio_block_call(S, F).
violation("tokio-no-block-on-in-async", (F, G), at(P,L,N)) :-
    async(F), call(at(P,L,N), F, _, _), target(at(P,L,N), G), not async(G), tokio_blocks(G),
    tokio_code(P).

rule("tokio-no-unbounded-channel", warn).
title("tokio-no-unbounded-channel", "Bounded mpsc channels are preferred over unbounded_channel").
why("tokio-no-unbounded-channel", "tokio::sync::mpsc::unbounded_channel provides no backpressure: a slow consumer lets memory grow without bound until OOM.").
fix("tokio-no-unbounded-channel", "Use tokio::sync::mpsc::channel(capacity) with an explicit bound, or accept intentional unbounded control channels in the baseline.").
applies("tokio-no-unbounded-channel", "*.rs").

scope("tokio-no-unbounded-channel", M) :- module(M, _, _).
violation("tokio-no-unbounded-channel", O, at(P,L,N)) :-
    target(at(P,L,N), "tokio.sync.mpsc.unbounded_channel"),
    call(at(P,L,N), O, _, _), tokio_code(P).
