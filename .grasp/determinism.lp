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

rule("no-system-clock-in-logic", error).
title("no-system-clock-in-logic", "Only grasp_core.serve reads the wall-clock time").
why("no-system-clock-in-logic", "Wall-clock reads in analysis logic break determinism and can drift across NTP steps or machines.").
fix("no-system-clock-in-logic", "Pass timestamps in from the caller or use std::time::Instant for elapsed timings.").
applies("no-system-clock-in-logic", "crates/*.rs").

clock_restricted(M) :- rs_lib(M), M != "grasp_core.serve".
scope("no-system-clock-in-logic", M) :- clock_restricted(M).
violation("no-system-clock-in-logic", O, S) :- call(S,O,_,_), target(S,"std.time.SystemTime.now"), def(O,_,M,_), clock_restricted(M).

rule("no-temp-dir-in-lib", error).
title("no-temp-dir-in-lib", "Library code does not touch std::env::temp_dir outside grasp_core.serve").
why("no-temp-dir-in-lib", "Reading the global temp directory couples library code to ambient machine state and leaves stale files behind.").
fix("no-temp-dir-in-lib", "Accept a directory path from the caller instead of calling std::env::temp_dir.").
applies("no-temp-dir-in-lib", "crates/*.rs").

temp_restricted(M) :- rs_lib(M), M != "grasp_core.serve".
scope("no-temp-dir-in-lib", M) :- temp_restricted(M).
violation("no-temp-dir-in-lib", O, S) :- call(S,O,_,_), target(S,"std.env.temp_dir"), def(O,_,M,_), temp_restricted(M).

rule("no-weak-hash", error).
title("no-weak-hash", "Code does not depend on MD5 or SHA-1").
why("no-weak-hash", "grasp hashes lockfiles and body signatures for integrity and deduplication. Weak hashes invite collisions.").
fix("no-weak-hash", "Use sha2 (SHA-256) or the existing body hash helper instead of md5 or sha1.").
applies("no-weak-hash", "crates/*.rs").

weak_hash_pkg("md5"). weak_hash_pkg("sha1").
weak_hash_call("md5.compute"). weak_hash_call("md5.Md5.new"). weak_hash_call("sha1.Sha1.new").
scope("no-weak-hash", M) :- rs_lib(M).
violation("no-weak-hash", M, At) :- imported(M,P,At), weak_hash_pkg(P), rs_lib(M).
violation("no-weak-hash", O, S) :- call(S,O,_,_), target(S,T), weak_hash_call(T), def(O,_,M,_), rs_lib(M).
