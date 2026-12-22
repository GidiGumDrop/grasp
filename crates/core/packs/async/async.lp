% Async code neither blocks nor forgets to wait.

rule("no-blocking-in-async", error).
title("no-blocking-in-async", "Async functions do not block, directly or through a helper").
why("no-blocking-in-async", "A blocking call stops every other request on the event loop until it returns. Behind two helper functions nobody sees it.").
fix("no-blocking-in-async", "Use the async version (asyncio.sleep, httpx.AsyncClient), or hand the call to asyncio.to_thread.").
applies("no-blocking-in-async", "*.py").
applies("no-blocking-in-async", "*.rs").

blocks("time.sleep"). blocks("std.thread.sleep").
blocks(("subprocess.run";"subprocess.call";"subprocess.check_call";"subprocess.check_output";"os.system")).
blocks(("requests.get";"requests.post";"requests.put";"requests.patch";"requests.delete";"requests.head";"requests.request")).
blocks(("httpx.get";"httpx.post";"httpx.put";"httpx.patch";"httpx.delete";"httpx.request")).
blocks(("urllib.request.urlopen";"socket.create_connection";"smtplib.SMTP";"psycopg2.connect")).

stalls(F, B) :- call(S, F, _, _), target(S, B), blocks(B).
stalls(F, B) :- call(S, F, _, _), target(S, G), stalls(G, B), not async(G).
scope("no-blocking-in-async", M) :- module(M, _, _).
violation("no-blocking-in-async", (F, B), S) :- async(F), own(F, _), call(S, F, _, _), target(S, B), blocks(B).
violation("no-blocking-in-async", (F, B), S) :- async(F), own(F, _), call(S, F, _, _), target(S, G), not async(G), stalls(G, B).

rule("no-missing-await", error).
title("no-missing-await", "The result of an async function is awaited").
why("no-missing-await", "In Python the function never runs at all. In TypeScript its errors are lost and the code after it runs too early.").
fix("no-missing-await", "Await the call. To let it run on its own, keep the task and handle its errors.").
applies("no-missing-await", "*").

scope("no-missing-await", M) :- module(M, _, _).
violation("no-missing-await", (F, G), S) :- discarded(S), target(S, G), async(G), not awaited(S), own_call(S, F), own(F, _).
