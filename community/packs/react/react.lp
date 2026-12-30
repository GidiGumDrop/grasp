% React JSX safety: raw HTML injection and external links opened in a new tab.

react_code(P) :- file(P, code, _).

rule("react-no-dangerously-set-inner-html", warn).
title("react-no-dangerously-set-inner-html", "JSX does not inject raw HTML with dangerouslySetInnerHTML").
why("react-no-dangerously-set-inner-html", "dangerouslySetInnerHTML skips React's escaping, so unsanitized text becomes script injection (XSS).").
fix("react-no-dangerously-set-inner-html", "Render JSX elements directly, or sanitize the HTML first and accept reviewed JSON-LD/sanitized sites in the baseline.").
applies("react-no-dangerously-set-inner-html", "*.tsx").
applies("react-no-dangerously-set-inner-html", "*.jsx").

% Structured JSON-LD script tags are a standard non-HTML use.
react_json_ld(S) :- element(S, _, "script"), attribute(S, "type", str("application/ld+json")).
scope("react-no-dangerously-set-inner-html", M) :- module(M, _, _).
violation("react-no-dangerously-set-inner-html", O, at(P,L,N)) :-
    element(at(P,L,N), O, _), attribute(at(P,L,N), "dangerouslySetInnerHTML", _),
    not react_json_ld(at(P,L,N)), react_code(P).

rule("react-no-target-blank-without-rel", warn).
title("react-no-target-blank-without-rel", "Links with target=\"_blank\" set rel=\"noopener noreferrer\"").
why("react-no-target-blank-without-rel", "Opening a new tab without an explicit rel leaks referrer data and weakens tab isolation on older browsers.").
fix("react-no-target-blank-without-rel", "Add rel=\"noopener noreferrer\" to the <a> element.").
applies("react-no-target-blank-without-rel", "*.tsx").
applies("react-no-target-blank-without-rel", "*.jsx").

scope("react-no-target-blank-without-rel", M) :- module(M, _, _).
violation("react-no-target-blank-without-rel", O, at(P,L,N)) :-
    element(at(P,L,N), O, "a"), attribute(at(P,L,N), "target", str("_blank")),
    not attribute(at(P,L,N), "rel", _), not attribute(at(P,L,N), "**", _),
    react_code(P).
