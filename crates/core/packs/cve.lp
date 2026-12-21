% Starter pack: cve
% Reachability-aware CVE check: fails only when code actually imports a vulnerable package.
% Generate vulns.jsonl with: grasp osv report.json --out .grasp/vulns.jsonl
% Run with: grasp check --facts .grasp/vulns.jsonl

external("vuln", 3).

rule("no-reachable-vuln", error).
title("no-reachable-vuln", "Do not import packages with known advisories").
why("no-reachable-vuln", "A lockfile warning only matters when production code actually imports or uses the vulnerable package.").
fix("no-reachable-vuln", "Upgrade the dependency to a patched version or remove the import.").
applies("no-reachable-vuln", "*").

active_vuln(Pkg, Id, Sev) :- vuln(Pkg, Id, Sev).
scope("no-reachable-vuln", M) :- module(M, _, _).
violation("no-reachable-vuln", (Pkg, Id, Sev), At) :-
    active_vuln(Pkg, Id, Sev),
    imports(M, Pkg, At, _),
    module(M, _, _).
violation("no-reachable-vuln", (Pkg, Id, Sev), At) :-
    active_vuln(Pkg, Id, Sev),
    import_source(M, Pkg, At),
    module(M, _, _).
