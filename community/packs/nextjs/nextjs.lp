% Next.js App Router: async dynamic APIs (v15+), Pages Router imports, and next/image.

nextjs_code(P) :- file(P, code, _).

rule("nextjs-no-sync-dynamic-api", error).
title("nextjs-no-sync-dynamic-api", "Next.js dynamic request APIs are awaited").
why("nextjs-no-sync-dynamic-api", "Since Next.js 15, cookies(), headers() and draftMode() return promises. Calling them without await breaks at runtime or yields a Promise instead of request data.").
fix("nextjs-no-sync-dynamic-api", "Await the call, for example `const cookieStore = await cookies()`.").
applies("nextjs-no-sync-dynamic-api", "*.ts").
applies("nextjs-no-sync-dynamic-api", "*.tsx").
applies("nextjs-no-sync-dynamic-api", "*.js").
applies("nextjs-no-sync-dynamic-api", "*.jsx").

nextjs_dynamic_api(("next/headers.cookies";"next/headers.headers";"next/headers.draftMode")).
scope("nextjs-no-sync-dynamic-api", M) :- module(M, _, _).
violation("nextjs-no-sync-dynamic-api", O, at(P,L,N)) :-
    target(at(P,L,N), T), nextjs_dynamic_api(T), not awaited(at(P,L,N)),
    call(at(P,L,N), O, _, _), nextjs_code(P).

rule("nextjs-no-head-in-app-router", error).
title("nextjs-no-head-in-app-router", "App Router files do not import next/head or next/document").
why("nextjs-no-head-in-app-router", "next/head and next/document belong to the Pages Router. Importing them under app/ fails or is ignored.").
fix("nextjs-no-head-in-app-router", "Export a `metadata` object or `generateMetadata` function instead of using next/head or next/document.").
applies("nextjs-no-head-in-app-router", "*.ts").
applies("nextjs-no-head-in-app-router", "*.tsx").
applies("nextjs-no-head-in-app-router", "*.js").
applies("nextjs-no-head-in-app-router", "*.jsx").

nextjs_app_dir(M) :- within(M, "app"), M != "app".
nextjs_app_dir(M) :- within(M, "src/app"), M != "src/app".
scope("nextjs-no-head-in-app-router", M) :- module(M, _, _).
violation("nextjs-no-head-in-app-router", M, at(P,L,N)) :-
    module(M, P, typescript), nextjs_app_dir(M), nextjs_code(P),
    import_source(M, ("next/head";"next/document"), at(P,L,N)).

rule("nextjs-no-img-element", warn).
title("nextjs-no-img-element", "Pages use next/image instead of raw <img> elements").
why("nextjs-no-img-element", "Raw <img> tags bypass automatic resizing, modern formats and layout-shift prevention.").
fix("nextjs-no-img-element", "Use `<Image>` from `next/image`, or accept intentional raw images in the baseline.").
applies("nextjs-no-img-element", "*.tsx").
applies("nextjs-no-img-element", "*.jsx").

nextjs_og_file(M) :- import_source(M, "next/og", _).
scope("nextjs-no-img-element", M) :- module(M, _, _).
violation("nextjs-no-img-element", O, at(P,L,N)) :-
    element(at(P,L,N), O, "img"), module(M, P, typescript), nextjs_code(P), not nextjs_og_file(M).
