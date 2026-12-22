% What React 19 took away: https://react.dev/blog/2024/04/25/react-19-upgrade-guide

rule("react-19-no-removed-calls", error).
title("react-19-no-removed-calls", "Code does not call what React 19 removed").
why("react-19-no-removed-calls", "These are undefined in React 19: the page fails when it gets there, which for an unmount or a fallback can be long after the upgrade.").
fix("react-19-no-removed-calls", "Use createRoot(..).render, hydrateRoot, root.unmount and refs. act is in react, createElement or JSX replaces createFactory.").
applies("react-19-no-removed-calls", "*.js").
applies("react-19-no-removed-calls", "*.jsx").
applies("react-19-no-removed-calls", "*.ts").
applies("react-19-no-removed-calls", "*.tsx").

react_19_gone("react-dom", ("render";"hydrate";"unmountComponentAtNode";"findDOMNode")).
react_19_gone("react", "createFactory").
% import { render } from "react-dom", and import * as ReactDOM from "react-dom"
react_19_call(S) :- target(S, ("react-dom.render";"react-dom.hydrate";"react.createFactory")).
react_19_call(S) :- target(S, ("react-dom.unmountComponentAtNode";"react-dom.findDOMNode")).
% import ReactDOM from "react-dom": X is what this file calls it.
react_19_call(at(P,L,N)) :-
    on(at(P,L,N), X), call(at(P,L,N), _, _, Name), react_19_gone(Source, Name),
    imports(M, X, at(P,I,C), _), import_source(M, Source, at(P,I,C)).
scope("react-19-no-removed-calls", M) :- module(M, _, _).
violation("react-19-no-removed-calls", O, S) :- react_19_call(S), call(S, O, _, _).
