% How the pipeline fits together: source -> IR -> facts -> rules -> verdicts.

rule("ir-is-pure", error).
title("ir-is-pure", "The parsers depend on nothing but the file they parse").
why("ir-is-pure", "IR depends only on file content. If parsing reads the clock, the environment, other files or hash seeds, results become non-deterministic and uncacheable.").
fix("ir-is-pure", "Keep the extractor crates (grasp_ir, grasp_syntax, grasp_python, grasp_rust, grasp_typescript, grasp_go, grasp_bash) off std::fs, std::env, std::time, std::process and std::net. Anything that needs other files belongs in the linker.").
applies("ir-is-pure", "crates/ir/*.rs").
applies("ir-is-pure", "crates/syntax/*.rs").
applies("ir-is-pure", "crates/python/*.rs").
applies("ir-is-pure", "crates/rust/*.rs").
applies("ir-is-pure", "crates/typescript/*.rs").
applies("ir-is-pure", "crates/go/*.rs").
applies("ir-is-pure", "crates/bash/*.rs").

parser(M) :- rs_lib(M), within(M,("grasp_ir";"grasp_syntax";"grasp_python";"grasp_rust";"grasp_typescript";"grasp_go";"grasp_bash")).
impure_use("std.fs"). impure_use("std.env"). impure_use("std.time"). impure_use("std.process").
impure_use("std.net"). impure_use("std.os").
impure_call("std.fs.read"). impure_call("std.fs.read_to_string"). impure_call("std.fs.read_dir").
impure_call("std.fs.metadata"). impure_call("std.fs.canonicalize"). impure_call("std.fs.File.open").
impure_call("std.env.var"). impure_call("std.env.vars"). impure_call("std.env.args").
impure_call("std.env.current_dir"). impure_call("std.time.SystemTime.now").
impure_call("std.time.Instant.now"). impure_call("std.process.Command.new").
scope("ir-is-pure", M) :- parser(M), module(M,_,_).
violation("ir-is-pure", M, At) :- parser(M), module(M,_,rust), imports(M,T,At,_), impure_use(T).
violation("ir-is-pure", M, At) :- parser(M), module(M,_,rust), import_source(M,T,At), impure_use(T).
violation("ir-is-pure", O, S) :- call(S,O,_,_), target(S,T), impure_call(T), def(O,_,M,_), parser(M).
violation("ir-is-pure", O, S) :- call(S,O,_,_), arg(S,_,ref(T)), impure_call(T), def(O,_,M,_), parser(M).

rule("library-is-quiet", error).
title("library-is-quiet", "Only the command line prints, reads arguments or exits").
why("library-is-quiet", "Sessions, the server and tests use the rest as a library. Output and exit codes are the command line's contract and change in one place.").
fix("library-is-quiet", "Return the value or an error, and let grasp_core.main or grasp_core.serve print it or turn it into an exit code.").
applies("library-is-quiet", "crates/*.rs").

terminal_module("grasp_core.main"). terminal_module("grasp_core.serve").
terminal("std.println"). terminal("std.eprintln"). terminal("std.print"). terminal("std.eprint").
terminal("std.dbg"). terminal("std.process.exit"). terminal("std.process.abort").
terminal("std.io.stdout"). terminal("std.io.stderr"). terminal("std.io.stdin"). terminal("std.env.args").
% A build script is no part of the library: it answers Cargo by printing.
build_script(M) :- module(M,"crates/core/build.rs",rust).
quiet(M) :- lib(M), not terminal_module(M), not build_script(M).
scope("library-is-quiet", M) :- quiet(M).
violation("library-is-quiet", O, S) :- call(S,O,_,_), target(S,T), terminal(T), def(O,_,M,_), quiet(M).

rule("no-layer-inversion-engine", error).
title("no-layer-inversion-engine", "The engine and linker do not depend on the CLI or language extractors").
why("no-layer-inversion-engine", "grasp_engine and grasp_link sit below the extractors and CLI. Importing upward turns the pipeline into a cycle and breaks reuse.").
fix("no-layer-inversion-engine", "Move shared types into grasp_ir, or pass data into grasp_engine and grasp_link from grasp_core.").
applies("no-layer-inversion-engine", "crates/engine/*.rs").
applies("no-layer-inversion-engine", "crates/link/*.rs").

imported_crate(M,U,At) :- imported(M,T,At), within(T,U).
imported_crate(M,U,At) :- import_source(M,U,At).

core_stage(M) :- rs_lib(M), within(M,("grasp_engine";"grasp_link")).
upper_crate("grasp_core"). upper_crate("grasp_python"). upper_crate("grasp_rust").
upper_crate("grasp_typescript"). upper_crate("grasp_go"). upper_crate("grasp_bash").
scope("no-layer-inversion-engine", M) :- core_stage(M).
violation("no-layer-inversion-engine", M, At) :- core_stage(M), imported_crate(M,U,At), upper_crate(U).

rule("no-cross-extractor-imports", error).
title("no-cross-extractor-imports", "Language extractors do not import each other").
why("no-cross-extractor-imports", "Each language extractor should compile and evolve independently. Shared parsing helpers belong in grasp_syntax and shared IR types in grasp_ir.").
fix("no-cross-extractor-imports", "Move the shared helper to grasp_syntax or grasp_ir instead of importing another extractor crate.").
applies("no-cross-extractor-imports", "crates/python/*.rs").
applies("no-cross-extractor-imports", "crates/rust/*.rs").
applies("no-cross-extractor-imports", "crates/typescript/*.rs").
applies("no-cross-extractor-imports", "crates/go/*.rs").
applies("no-cross-extractor-imports", "crates/bash/*.rs").

extractor_crate("grasp_python"). extractor_crate("grasp_rust").
extractor_crate("grasp_typescript"). extractor_crate("grasp_go"). extractor_crate("grasp_bash").
extractor_mod(M,K) :- rs_lib(M), extractor_crate(K), within(M,K).
scope("no-cross-extractor-imports", M) :- extractor_mod(M,_).
violation("no-cross-extractor-imports", M, At) :- extractor_mod(M,K), imported_crate(M,O,At), extractor_crate(O), O != K.

rule("no-io-in-engine", error).
title("no-io-in-engine", "The engine and linker perform no filesystem, env, process, network or clock I/O").
why("no-io-in-engine", "Keeping grasp_engine and grasp_link pure makes rule evaluation deterministic, testable in memory, and independent of OS state.").
fix("no-io-in-engine", "Read files, environment variables, clocks and subprocesses in grasp_core and pass the values in.").
applies("no-io-in-engine", "crates/engine/*.rs").
applies("no-io-in-engine", "crates/link/*.rs").

engine_io_use("std.fs"). engine_io_use("std.env"). engine_io_use("std.process").
engine_io_use("std.net"). engine_io_use("std.time").
scope("no-io-in-engine", M) :- core_stage(M).
violation("no-io-in-engine", M, At) :- core_stage(M), module(M,_,rust), imports(M,T,At,_), engine_io_use(T).
violation("no-io-in-engine", M, At) :- core_stage(M), module(M,_,rust), import_source(M,T,At), engine_io_use(T).
violation("no-io-in-engine", O, S) :- call(S,O,_,_), target(S,T), impure_call(T), def(O,_,M,_), core_stage(M).

rule("no-shell-in-lib", error).
title("no-shell-in-lib", "Only designated grasp_core modules spawn subprocesses").
why("no-shell-in-lib", "Subprocess execution is slow, platform-sensitive and a security boundary. Keeping it in a small allowlist keeps it auditable.").
fix("no-shell-in-lib", "Route subprocess calls through grasp_core.{source,outcome,serve,external} instead of calling std::process::Command elsewhere.").
applies("no-shell-in-lib", "crates/*.rs").

command_allowed("grasp_core.source"). command_allowed("grasp_core.outcome").
command_allowed("grasp_core.serve"). command_allowed("grasp_core.external").
command_restricted(M) :- rs_lib(M), not command_allowed(M).
scope("no-shell-in-lib", M) :- command_restricted(M).
violation("no-shell-in-lib", M, At) :- command_restricted(M), imports(M,"std.process.Command",At,_).
violation("no-shell-in-lib", O, S) :- call(S,O,_,_), target(S,"std.process.Command.new"), def(O,_,M,_), command_restricted(M).
violation("no-shell-in-lib", O, S) :- call(S,O,_,_), arg(S,_,ref("std.process.Command.new")), def(O,_,M,_), command_restricted(M).
