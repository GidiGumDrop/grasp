rule("gateways", error).
title("gateways", "A package with a part of its own is used only through that part").
why("gateways", "Used from several places, the package's errors, settings and upgrades have to be dealt with in all of them.").
fix("gateways", "Call the part that wraps the package, and add there what is missing.").
applies("gateways", "*").

scope("gateways", M) :- app(M, _).
wraps(M, Pkg) :- gateway(Pkg, A), within(M, A).
violation("gateways", (M, Pkg), at(P,L,K)) :-
    gateway(Pkg, _), imports_package(M, Pkg, at(P,L,K)), app(M, P), not wraps(M, Pkg).
