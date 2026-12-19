% The same input gives the same answer, every run, on every machine.

rule("no-hash-order", error).
title("no-hash-order", "Results never depend on hash seeds, object addresses or chance").
why("no-hash-order", "std's HashMap and HashSet are seeded per process, so the order they iterate in changes from run to run and breaks determinism.").
fix("no-hash-order", "Iterate a BTreeMap or an FxHashMap, or sort first; a std HashMap is fine for lookups.").
applies("no-hash-order", "crates/*.rs").

% Rust: std's HashMap and HashSet are seeded per process, so the order they iterate in changes
% from run to run. Looking a key up is fine.
chance("std.collections.HashMap.iter"). chance("std.collections.HashMap.iter_mut").
chance("std.collections.HashMap.keys"). chance("std.collections.HashMap.values").
chance("std.collections.HashMap.values_mut"). chance("std.collections.HashMap.into_iter").
chance("std.collections.HashMap.into_keys"). chance("std.collections.HashMap.into_values").
chance("std.collections.HashMap.drain"). chance("std.collections.HashSet.iter").
chance("std.collections.HashSet.into_iter"). chance("std.collections.HashSet.drain").
chance("std.collections.hash_map.RandomState.new"). chance("std.hash.RandomState.new").
scope("no-hash-order", M) :- lib(M).
violation("no-hash-order", O, S) :- call(S,O,_,_), target(S,T), chance(T), def(O,_,M,_), lib(M).
violation("no-hash-order", O, S) :- call(S,O,_,_), arg(S,_,ref(T)), chance(T), def(O,_,M,_), lib(M).
violation("no-hash-order", M, At) :- imported(M,("rand";"uuid"),At), rs_lib(M).
