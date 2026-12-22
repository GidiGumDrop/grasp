% What grasp's own code is, and the words the other rule files share.

% Sample code for the Polar rules. `grasp test --rules examples/polar` checks it.
exclude("examples/*").

% The packs' examples, good and bad code. `grasp init` installs them, and tests check them there.
exclude("crates/core/packs/*").

% The same for packs from the community: crates/core/tests/community.rs checks them.
exclude("community/*").

% Library code: the Rust crates in crates/ without their tests, examples, and benchmarks.
rs_lib(M) :- module(M,_,rust), not rs_aside(M).
rs_aside(M) :- module(M,_,rust), segment(M,("tests";"examples";"benches")).
lib(M) :- rs_lib(M).
lib_def(S,K,M,At) :- def(S,K,M,At), lib(M).
test_module(M) :- module(M,_,rust), segment(M,"tests").

% Written by scripts, not by hand: tables of Unicode and codec data.
exclude("crates/link/src/tables.rs").
exclude("crates/python/src/codecs/tables.rs").

% The module an import statement reaches: the module itself if it is a file here,
% else the module it names.
imported(M,T,At) :- imports(M,T,At,_), module(T,_,_).
imported(M,S,At) :- imports(M,T,At,_), not module(T,_,_), import_source(M,S,At).
