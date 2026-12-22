% Packages with known advisories that the code really imports.
%   grasp osv report.json --out .grasp/vulns.jsonl
%   grasp check --facts .grasp/vulns.jsonl

external("vuln", 3).

rule("no-reachable-vuln", error).
title("no-reachable-vuln", "Packages with a known vulnerability are not imported").
why("no-reachable-vuln", "The advisory is public, so anyone can look up how to use it against this code.").
fix("no-reachable-vuln", "Upgrade the package to a fixed version, or stop importing it.").
applies("no-reachable-vuln", "*").

scope("no-reachable-vuln", M) :- module(M, _, _).
violation("no-reachable-vuln", (Pkg, Id, Severity), At) :- vuln(Pkg, Id, Severity), imports_package(_, Pkg, At).
